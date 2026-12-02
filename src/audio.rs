use objc2::rc::Retained;
use objc2_av_foundation::{
    AVMediaTypeAudio, AVCaptureAudioPreviewOutput, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureSession,
};

#[derive(Debug, Clone, PartialEq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
}

/// Audio capture runs in its own AVCaptureSession, completely separate from
/// the video session. Keeping them apart avoids AVFoundation synchronising
/// the two streams and dropping video frames when audio is enabled.
pub struct AudioEngine {
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureAudioPreviewOutput>,
    volume: f32,
}

impl AudioEngine {
    pub fn open(device_id: &str) -> Result<Self, String> {
        let device = find_audio_device(device_id)
            .ok_or_else(|| format!("audio device {device_id} not found"))?;
        let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
            .map_err(|error| error.localizedDescription().to_string())?;

        let session = unsafe { AVCaptureSession::new() };
        let output = unsafe { AVCaptureAudioPreviewOutput::new() };
        unsafe {
            output.setVolume(1.0);
            session.beginConfiguration();
        }

        if !unsafe { session.canAddInput(&input) } {
            return Err("the capture session refused the audio input".to_string());
        }
        unsafe {
            session.addInput(&input);
        }
        if !unsafe { session.canAddOutput(&output) } {
            return Err("the capture session refused the audio output".to_string());
        }
        unsafe {
            session.addOutput(&output);
            session.commitConfiguration();
            session.startRunning();
        }

        Ok(Self {
            session,
            output,
            volume: 1.0,
        })
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        unsafe {
            self.output.setVolume(self.volume);
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        unsafe {
            self.output
                .setVolume(if muted { 0.0 } else { self.volume });
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        unsafe {
            self.session.stopRunning();
        }
    }
}

#[allow(deprecated)]
pub fn list_audio_inputs() -> Vec<AudioDeviceInfo> {
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(AVMediaTypeAudio.unwrap()) };
    let mut inputs: Vec<(AudioDeviceInfo, bool)> = devices
        .iter()
        .filter(|device| unsafe { device.isConnected() })
        .map(|device| {
            let name = unsafe { device.localizedName() }.to_string();
            let external = is_probably_external(&name);
            (
                AudioDeviceInfo {
                    id: unsafe { device.uniqueID() }.to_string(),
                    name,
                },
                external,
            )
        })
        .collect();

    if inputs.iter().any(|(_, external)| *external) {
        inputs.retain(|(_, external)| *external);
    }
    inputs.sort_by(|a, b| {
        (!is_probably_external(&a.0.name))
            .cmp(&(!is_probably_external(&b.0.name)))
            .then(a.0.name.cmp(&b.0.name))
    });
    inputs.into_iter().map(|(info, _)| info).collect()
}

#[allow(deprecated)]
pub fn find_audio_device(unique_id: &str) -> Option<Retained<AVCaptureDevice>> {
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(AVMediaTypeAudio.unwrap()) };
    devices.iter().find(|device| {
        let connected = unsafe { device.isConnected() };
        let id = unsafe { device.uniqueID() }.to_string();
        connected && id.as_str() == unique_id
    })
}

fn is_probably_external(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("usb") || lower.contains("capture") || lower.contains("uvc")
}
