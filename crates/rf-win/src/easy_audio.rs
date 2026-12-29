//! EasyAudio: unified model for per-application volume, output switching, and media controls.

use serde::{Deserialize, Serialize};

/// An audio output device exposed to EasyAudio.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// One application's audio session inside the EasyAudio mixer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppAudioSession {
    pub pid: u32,
    pub app_name: String,
    pub volume: f32,
    pub muted: bool,
}

/// Current media transport state.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MediaTransportState {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_next: bool,
    pub can_prev: bool,
}

/// Snapshot rendered by the EasyAudio panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSnapshot {
    pub master_volume: f32,
    pub master_muted: bool,
    pub outputs: Vec<AudioDevice>,
    pub apps: Vec<AppAudioSession>,
    pub media: Option<MediaTransportState>,
}

/// User actions produced by EasyAudio controls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AudioAction {
    SetMasterVolume { volume: f32 },
    ToggleMasterMute,
    SetAppVolume { pid: u32, volume: f32 },
    ToggleAppMute { pid: u32 },
    SelectOutput { device_id: String },
    MediaPlayPause,
    MediaNext,
    MediaPrev,
}

/// Clamps a requested volume ratio into `[0.0, 1.0]`.
pub fn clamp_volume(volume: f32) -> f32 {
    if !volume.is_finite() {
        return 0.0;
    }
    volume.clamp(0.0, 1.0)
}

/// Applies an [`AudioAction`] to an in-memory [`AudioSnapshot`] (used for optimistic UI & tests).
pub fn apply_action(snapshot: &mut AudioSnapshot, action: &AudioAction) {
    match action {
        AudioAction::SetMasterVolume { volume } => {
            snapshot.master_volume = clamp_volume(*volume);
        }
        AudioAction::ToggleMasterMute => {
            snapshot.master_muted = !snapshot.master_muted;
        }
        AudioAction::SetAppVolume { pid, volume } => {
            if let Some(app) = snapshot.apps.iter_mut().find(|a| a.pid == *pid) {
                app.volume = clamp_volume(*volume);
            }
        }
        AudioAction::ToggleAppMute { pid } => {
            if let Some(app) = snapshot.apps.iter_mut().find(|a| a.pid == *pid) {
                app.muted = !app.muted;
            }
        }
        AudioAction::SelectOutput { device_id } => {
            for dev in &mut snapshot.outputs {
                dev.is_default = &dev.id == device_id;
            }
        }
        AudioAction::MediaPlayPause => {
            if let Some(m) = &mut snapshot.media {
                m.playing = !m.playing;
            }
        }
        AudioAction::MediaNext | AudioAction::MediaPrev => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easy_audio_clamps_volume_switches_output_and_toggles_media() {
        let mut snap = AudioSnapshot {
            master_volume: 0.5,
            master_muted: false,
            outputs: vec![
                AudioDevice { id: "spk".into(), name: "Speakers".into(), is_default: true },
                AudioDevice { id: "hp".into(), name: "Headphones".into(), is_default: false },
            ],
            apps: vec![
                AppAudioSession { pid: 100, app_name: "Browser".into(), volume: 0.8, muted: false },
            ],
            media: Some(MediaTransportState {
                title: "Track".into(),
                artist: "Artist".into(),
                playing: true,
                can_next: true,
                can_prev: true,
            }),
        };

        apply_action(&mut snap, &AudioAction::SetMasterVolume { volume: 1.8 });
        assert_eq!(snap.master_volume, 1.0);
        apply_action(&mut snap, &AudioAction::SetAppVolume { pid: 100, volume: f32::NAN });
        assert_eq!(snap.apps[0].volume, 0.0);
        apply_action(&mut snap, &AudioAction::ToggleAppMute { pid: 100 });
        assert!(snap.apps[0].muted);
        apply_action(&mut snap, &AudioAction::SelectOutput { device_id: "hp".into() });
        assert!(!snap.outputs[0].is_default && snap.outputs[1].is_default);
        apply_action(&mut snap, &AudioAction::MediaPlayPause);
        assert!(!snap.media.as_ref().unwrap().playing);
    }
}
