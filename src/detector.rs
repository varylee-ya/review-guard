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
}

impl Detector {
    pub fn new(cfg: &Config) -> Self {
        let state_path = cfg.state_path();
        let prompted = load_state(&state_path)
            .map(|s| s.prompted_ids.into_iter().collect())
            .unwrap_or_default();
        Self {
            mode: cfg.monitor.trigger_mode,
            state_path,
            prompted,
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
                let current: HashSet<String> = snap.ids.iter().cloned().collect();
                let fresh: Vec<String> = current
                    .iter()
                    .filter(|id| !self.prompted.contains(*id))
                    .cloned()
                    .collect();
                if fresh.is_empty() {
                    return Decision::Skip("无新增任务".to_string());
                }
                let new_count = fresh.len();
                for id in fresh {
                    self.prompted.insert(id);
                }
                // 注意：这里不裁剪已消失的 ID——页面瞬时只渲染出部分任务时，
                // 裁剪会导致旧任务再次出现时被误判为新增。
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
