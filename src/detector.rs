//! 触发判断与状态持久化
//!
//! - any 模式：只要当前有任务就触发提示
//! - new 模式：与上次已提示的任务 ID 集合比对，出现新任务才触发
//!
//! 状态写入本地 JSON 文件，程序重启后仍可比对。

use crate::cdp::TaskSnapshot;
use crate::config::{Config, TriggerMode};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct State {
    /// 已经提示过的任务 ID 集合
    prompted_ids: Vec<String>,
    /// 上次读取到的任务总数（分页合计）。new 模式下仅当总数“增加”时才可能意味着
    /// 其它分页出现了新任务；总数减少（处理完任务）不算新增
    #[serde(default)]
    last_total: usize,
}

/// 判断结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 不提示，附带原因
    Skip(String),
    /// 提示。new_count=本次新增数量（any 模式固定为 0）；task_count=当前任务数
    Alert {
        new_count: usize,
        task_count: usize,
    },
}

pub struct Detector {
    mode: TriggerMode,
    state_path: PathBuf,
    prompted: HashSet<String>,
    last_total: usize,
}

impl Detector {
    pub fn new(cfg: &Config) -> Self {
        let state_path = cfg.state_path();
        let st = load_state(&state_path).unwrap_or_default();
        Self {
            mode: cfg.monitor.trigger_mode,
            state_path,
            // 顺便清掉旧版本写进状态的合成分页标记（#total=N）
            prompted: st
                .prompted_ids
                .into_iter()
                .filter(|id| !id.trim().is_empty() && !id.starts_with("#total="))
                .collect(),
            last_total: st.last_total,
        }
    }

    /// 配置热加载时更新触发模式
    pub fn set_mode(&mut self, mode: TriggerMode) {
        self.mode = mode;
    }

    /// 根据一次任务快照做出判断。new 模式下会把新任务记入已提示集合落盘。
    pub fn decide(&mut self, snap: &TaskSnapshot) -> Decision {
        if snap.count == 0 {
            // 不清理已提示集合：页面刷新瞬间可能短暂读到空列表，
            // 清理会导致同一批任务在下一轮被误判为新增。
            return Decision::Skip("当前无任务".to_string());
        }

        match self.mode {
            TriggerMode::Any => Decision::Alert {
                new_count: 0,
                task_count: snap.count,
            },
            TriggerMode::New => {
                // 过滤空 ID 与历史遗留的合成分页标记（#total=N 不是任务，不能参与新增判断）
                let current: HashSet<String> = snap
                    .ids
                    .iter()
                    .filter(|id| !id.trim().is_empty() && !id.starts_with("#total="))
                    .cloned()
                    .collect();
                let fresh: Vec<String> = current
                    .iter()
                    .filter(|id| !self.prompted.contains(*id))
                    .cloned()
                    .collect();
                // 当前页只显示部分行（分页）时，新任务可能出现在其它页：
                // 只有任务总数比上次“增加”才视为新增；总数减少（处理完任务）不算新增
                let prev_total = self.last_total;
                let total_delta = if prev_total > 0 {
                    snap.count.saturating_sub(prev_total)
                } else {
                    0
                };
                if fresh.is_empty() && total_delta == 0 {
                    // 首次运行（无历史总数）只建立基线，不把存量任务当新增
                    if self.last_total != snap.count {
                        self.last_total = snap.count;
                        let _ = self.save();
                    }
                    return Decision::Skip(if prev_total > 0 && snap.count < prev_total {
                        format!("无新增任务（当前共 {} 条）", snap.count)
                    } else {
                        "无新增任务".to_string()
                    });
                }
                let new_count = fresh.len().max(total_delta).max(1);
                for id in fresh {
                    self.prompted.insert(id);
                }
                // 注意：这里不裁剪已消失的 ID——页面瞬时只渲染出部分任务时，
                // 裁剪会导致旧任务再次出现时被误判为新增。
                self.last_total = snap.count;
                let _ = self.save();

                Decision::Alert {
                    new_count,
                    task_count: snap.count,
                }
            }
        }
    }

    fn save(&self) -> Result<()> {
        let state = State {
            prompted_ids: self.prompted.iter().cloned().collect(),
            last_total: self.last_total,
        };
        let text = serde_json::to_string_pretty(&state).context("序列化状态失败")?;
        std::fs::write(&self.state_path, text)
            .with_context(|| format!("写入状态文件失败: {}", self.state_path.display()))
    }

    /// 供启动日志显示已加载多少历史 ID
    pub fn prompted_count(&self) -> usize {
        self.prompted.len()
    }
}

fn load_state(path: &Path) -> Result<State> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("读取状态文件失败: {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("解析状态文件失败: {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_cfg(name: &str) -> (Config, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "review-guard-detector-test-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = Config::default();
        cfg.base_dir = dir.clone();
        cfg.monitor.state_file = "state.json".to_string();
        (cfg, dir)
    }

    fn snap(ids: &[&str], count: usize) -> TaskSnapshot {
        TaskSnapshot {
            ids: ids.iter().map(|s| s.to_string()).collect(),
            count,
        }
    }

    #[test]
    fn new_mode_ignores_total_decrease_after_task_done() {
        let (cfg, dir) = temp_cfg("decrease");
        let mut d = Detector::new(&cfg);
        // 首屏 2 行、共 10 条：首次出现的新 ID 提醒一次
        let r = d.decide(&snap(&["101", "102"], 10));
        assert!(matches!(r, Decision::Alert { new_count: 2, task_count: 10 }));
        // 处理掉一条：总数 10 -> 9，旧 ID 仍在内，不算新增
        let r = d.decide(&snap(&["101"], 9));
        assert!(matches!(r, Decision::Skip(_)), "总数减少不应提醒: {:?}", r);
        // 再刷新同样数据仍不提醒
        let r = d.decide(&snap(&["101"], 9));
        assert!(matches!(r, Decision::Skip(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_mode_alerts_when_total_increases_without_visible_new_row() {
        let (cfg, dir) = temp_cfg("increase");
        let mut d = Detector::new(&cfg);
        let _ = d.decide(&snap(&["101", "102"], 10));
        // 新任务落在其它分页，当前页两行 ID 不变，但总数 10 -> 12
        let r = d.decide(&snap(&["101", "102"], 12));
        assert!(matches!(r, Decision::Alert { new_count: 2, task_count: 12 }), "{:?}", r);
        // 下一轮总数不变，不再提醒
        let r = d.decide(&snap(&["101", "102"], 12));
        assert!(matches!(r, Decision::Skip(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_mode_does_not_double_count_synthetic_total_id() {
        let (cfg, dir) = temp_cfg("synthetic");
        let mut d = Detector::new(&cfg);
        // 旧版抓取可能仍带 #total=N，不能把它当新任务
        let r = d.decide(&snap(&["101", "#total=20"], 20));
        assert!(matches!(r, Decision::Alert { new_count: 1, task_count: 20 }), "{:?}", r);
        let r = d.decide(&snap(&["101", "#total=19"], 19));
        assert!(matches!(r, Decision::Skip(_)), "总数减少/合成 ID 变化不应提醒: {:?}", r);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_mode_first_run_only_builds_baseline_when_no_rows() {
        let (cfg, dir) = temp_cfg("baseline");
        let mut d = Detector::new(&cfg);
        // 只有分页总数、拿不到行 ID 时，首次运行不把存量当新增
        let r = d.decide(&snap(&[], 20));
        assert!(matches!(r, Decision::Skip(_)));
        // 之后总数增加才提醒
        let r = d.decide(&snap(&[], 21));
        assert!(matches!(r, Decision::Alert { new_count: 1, task_count: 21 }));
        // 重新加载后基线仍在，不重复提醒
        let mut d2 = Detector::new(&cfg);
        let r = d2.decide(&snap(&[], 21));
        assert!(matches!(r, Decision::Skip(_)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
