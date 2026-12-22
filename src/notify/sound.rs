//! 声音提示：
//! - Windows：用 rodio 播放 wav / mp3；未指定文件时播放内置提示音
//! - 其他平台（Linux / UOS）：不链接 ALSA，改为调用系统自带的播放命令
//!   （paplay / pw-play / aplay / ffplay / mpv / play），未指定文件时播放合成提示音

use crate::config::SoundConfig;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct SoundPlayer {
    /// None 表示使用内置提示音
    file: Option<PathBuf>,
    volume: f32,
    playing: Arc<AtomicBool>,
}

impl SoundPlayer {
    pub fn new(cfg: &SoundConfig, base_dir: &Path) -> Result<Self> {
        let file = if cfg.file.trim().is_empty() {
            None
        } else {
            let p = PathBuf::from(cfg.file.trim());
            let p = if p.is_absolute() { p } else { base_dir.join(p) };
            if !p.exists() {
                return Err(anyhow::anyhow!("音频文件不存在: {}", p.display()));
            }
            Some(p)
        };
        Ok(Self {
            file,
            volume: cfg.volume.clamp(0.0, 1.0) as f32,
            playing: Arc::new(AtomicBool::new(false)),
        })
    }

    /// 试听（设置界面「测试声音」按钮用）：按给定配置同步播放一次，直接把失败原因返回给界面
    pub fn test_play(cfg: &SoundConfig, base_dir: &Path) -> Result<()> {
        let player = Self::new(cfg, base_dir)?;
        play_blocking(player.file.as_deref(), player.volume)
    }

    /// 播放一次。在独立线程中执行，前一次未播完时跳过，避免叠加。
    pub fn play(&self) -> Result<()> {
        if self.playing.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let file = self.file.clone();
        let volume = self.volume;
        let flag = self.playing.clone();
        std::thread::spawn(move || {
            if let Err(e) = play_blocking(file.as_deref(), volume) {
                eprintln!("[声音] 播放失败: {}", e);
            }
            flag.store(false, Ordering::SeqCst);
        });
        Ok(())
    }
}

#[cfg(windows)]
fn play_blocking(path: Option<&Path>, volume: f32) -> Result<()> {
    use anyhow::Context;
    use rodio::{Decoder, OutputStream, Sink, Source};
    use std::fs::File;
    use std::io::BufReader;
    use std::time::Duration;

    let (_stream, stream_handle) =
        OutputStream::try_default().context("无法打开音频输出设备")?;
    let sink = Sink::try_new(&stream_handle).context("创建音频 Sink 失败")?;
    sink.set_volume(volume);

    match path {
        Some(p) => {
            let file =
                File::open(p).with_context(|| format!("打开音频文件失败: {}", p.display()))?;
            let source = Decoder::new(BufReader::new(file))
                .with_context(|| format!("解码音频失败（仅支持 wav/mp3）: {}", p.display()))?;
            sink.append(source);
        }
        None => {
            // 内置提示音：880Hz 两声短促蜂鸣
            let beep = rodio::source::SineWave::new(880.0)
                .take_duration(Duration::from_millis(180))
                .amplify(0.25)
                .fade_in(Duration::from_millis(10));
            let beep2 = rodio::source::SineWave::new(880.0)
                .take_duration(Duration::from_millis(180))
                .amplify(0.25);
            sink.append(beep);
            sink.append(beep2);
        }
    }
    sink.sleep_until_end();
    Ok(())
}

/// 非 Windows：调用系统已有的命令行播放器，避免依赖 libasound 等系统库
#[cfg(not(windows))]
fn play_blocking(path: Option<&Path>, volume: f32) -> Result<()> {
    let file = match path {
        Some(p) => p.to_path_buf(),
        None => write_builtin_wav(volume)?,
    };

    let vol_pct = (volume.clamp(0.0, 1.0) * 100.0).round() as i32;
    let vol_str = format!("{:.2}", volume.clamp(0.0, 1.0));
    let file_str = file.to_string_lossy().to_string();

    // 依次尝试：PulseAudio / PipeWire / ALSA / ffmpeg / mpv / sox
    let candidates: Vec<(&str, Vec<String>)> = vec![
        ("paplay", vec![file_str.clone()]),
        ("pw-play", vec![format!("--volume={}", vol_str), file_str.clone()]),
        ("aplay", vec!["-q".into(), file_str.clone()]),
        (
            "ffplay",
            vec![
                "-nodisp".into(),
                "-autoexit".into(),
                "-loglevel".into(),
                "quiet".into(),
                "-volume".into(),
                vol_pct.to_string(),
                file_str.clone(),
            ],
        ),
        (
            "mpv",
            vec![
                "--no-video".into(),
                "--really-quiet".into(),
                format!("--volume={}", vol_pct),
                file_str.clone(),
            ],
        ),
        ("play", vec!["-q".into(), file_str.clone()]),
    ];

    for (cmd, args) in &candidates {
        match std::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            Ok(st) if st.success() => return Ok(()),
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => continue,
        }
    }
    anyhow::bail!("未找到可用的音频播放命令（可安装 pulseaudio-utils / alsa-utils / ffmpeg 之一）")
}

/// 生成内置提示音 WAV（880Hz 两声短促蜂鸣，单声道 16bit 44.1kHz）
#[cfg(not(windows))]
fn write_builtin_wav(volume: f32) -> Result<PathBuf> {
    const RATE: u32 = 44_100;
    let amp = (0.25 * volume.clamp(0.0, 1.0) * i16::MAX as f32) as f32;
    let mut samples: Vec<i16> = Vec::new();
    let tone = |samples: &mut Vec<i16>, ms: u32| {
        let n = RATE * ms / 1000;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let fade = if i < 441 { i as f32 / 441.0 } else { 1.0 };
            samples.push((880.0f32 * 2.0 * std::f32::consts::PI * t).sin().mul_add(amp * fade, 0.0) as i16);
        }
    };
    let silence = |samples: &mut Vec<i16>, ms: u32| {
        let n = RATE * ms / 1000;
        for _ in 0..n {
            samples.push(0);
        }
    };
    tone(&mut samples, 180);
    silence(&mut samples, 120);
    tone(&mut samples, 180);

    let data_len = (samples.len() * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_len as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&RATE.to_le_bytes());
    buf.extend_from_slice(&(RATE * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }

    let path = std::env::temp_dir().join("review-guard-beep.wav");
    std::fs::write(&path, buf)?;
    Ok(path)
}
