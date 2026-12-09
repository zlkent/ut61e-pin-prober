use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy)]
pub enum BeepKind {
    /// 读数已采稳锁定（清脆单高音，听到即可抬笔）
    Captured,
    /// 波动/电容充电超时兜底锁定（双音提示，听到即可抬笔）
    CapturedUnstable,
    /// 检测到抬笔，自动切到下一脚（轻快高音）
    NextPin,
    /// 本轮引脚测量全部完成（三音阶和弦）
    Finished,
    /// 告警/档位不匹配（低沉警示音）
    Error,
}

static AUDIO_TX: OnceLock<Sender<BeepKind>> = OnceLock::new();

fn audio_sender() -> &'static Sender<BeepKind> {
    AUDIO_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<BeepKind>();
        std::thread::Builder::new()
            .name("ut61e-audio".into())
            .spawn(move || {
                while let Ok(kind) = rx.recv() {
                    play_sync(kind);
                }
            })
            .ok();
        tx
    })
}

/// 非阻塞播放提示音
pub fn play_beep(enabled: bool, kind: BeepKind) {
    if !enabled {
        return;
    }
    let _ = audio_sender().send(kind);
}

/// 合成 44.1kHz 单声道 16-bit PCM WAV 音频字节流
/// `tones`: `(频率Hz, 持续时间ms, 尾部静音间隔ms)`；频率 <= 0 表示静音
pub fn build_wav_pcm16(tones: &[(f32, u32, u32)]) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    const AMPLITUDE: f32 = 11_000.0; // 约 33% 满幅，清晰而不刺耳

    let mut samples: Vec<i16> = Vec::new();
    let fade_len = (SAMPLE_RATE * 6 / 1000).max(1) as usize; // 6ms 淡入淡出避免爆音

    for &(freq, dur_ms, gap_ms) in tones {
        let n_samples = (SAMPLE_RATE * dur_ms / 1000) as usize;
        for i in 0..n_samples {
            if freq <= 0.0 {
                samples.push(0);
                continue;
            }
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = (2.0 * std::f32::consts::PI * freq * t).sin();
            let env = if i < fade_len {
                i as f32 / fade_len as f32
            } else if i + fade_len > n_samples {
                (n_samples - i) as f32 / fade_len as f32
            } else {
                1.0
            };
            samples.push((raw * env * AMPLITUDE) as i16);
        }
        let gap_samples = (SAMPLE_RATE * gap_ms / 1000) as usize;
        samples.extend(std::iter::repeat_n(0i16, gap_samples));
    }

    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;

    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format = 1
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // Block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn wav_for_kind(kind: BeepKind) -> Vec<u8> {
    match kind {
        BeepKind::Captured => build_wav_pcm16(&[(1318.5, 110, 0)]),
        BeepKind::CapturedUnstable => build_wav_pcm16(&[(987.8, 75, 35), (1318.5, 95, 0)]),
        BeepKind::NextPin => build_wav_pcm16(&[(1760.0, 70, 0)]),
        BeepKind::Finished => build_wav_pcm16(&[(1046.5, 80, 25), (1318.5, 80, 25), (1568.0, 150, 0)]),
        BeepKind::Error => build_wav_pcm16(&[(370.0, 180, 0)]),
    }
}

#[cfg(windows)]
fn play_sync(kind: BeepKind) {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    let wav = wav_for_kind(kind);
    unsafe {
        PlaySoundW(
            wav.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_SYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(target_os = "macos")]
fn play_sync(kind: BeepKind) {
    let wav = wav_for_kind(kind);
    let path = std::env::temp_dir().join(format!("ut61e_beep_{}.wav", kind as u8));
    if !path.exists() {
        let _ = std::fs::write(&path, &wav);
    }
    match std::process::Command::new("afplay").arg(&path).status() {
        Ok(st) if st.success() => {}
        _ => eprint!("\x07"),
    }
}

#[cfg(target_os = "linux")]
fn play_sync(kind: BeepKind) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let wav = wav_for_kind(kind);
    if let Ok(mut child) = Command::new("aplay")
        .args(["-q", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&wav);
        }
        if let Ok(st) = child.wait() {
            if st.success() {
                return;
            }
        }
    }

    let path = std::env::temp_dir().join(format!("ut61e_beep_{}.wav", kind as u8));
    if !path.exists() {
        let _ = std::fs::write(&path, &wav);
    }
    if let Ok(st) = Command::new("paplay")
        .arg(&path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        if st.success() {
            return;
        }
    }

    eprint!("\x07");
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn play_sync(_kind: BeepKind) {
    eprint!("\x07");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_and_payload_length_are_valid() {
        let wav = build_wav_pcm16(&[(1000.0, 100, 0)]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        // 100ms at 44100Hz = 4410 samples = 8820 bytes
        let data_len = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]);
        assert_eq!(data_len, 8820);
        assert_eq!(wav.len(), 44 + 8820);
    }
}
