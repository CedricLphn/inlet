use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_av_foundation::{
    AVFrameRateRange, AVMediaTypeVideo, AVCaptureConnection, AVCaptureDevice,
    AVCaptureDeviceFormat, AVCaptureDeviceInput, AVCaptureDeviceTypeExternal,
    AVCaptureDeviceTypeExternalUnknown, AVCaptureOutput, AVCaptureSession,
    AVCaptureVideoDataOutput, AVCaptureVideoDataOutputSampleBufferDelegate,
    AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspect,
};
use objc2_core_media::{CMVideoFormatDescriptionGetDimensions, CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_foundation::NSObject;
use objc2_foundation::NSObjectProtocol;

use crate::model::{best_format, VideoDeviceInfo, VideoFormatInfo};
use crate::preview_view::attach_preview_layer;

pub struct FormatEntry {
    pub info: VideoFormatInfo,
    pub format: Retained<AVCaptureDeviceFormat>,
}

pub struct CaptureEngine {
    session: Retained<AVCaptureSession>,
    preview_layer: Retained<AVCaptureVideoPreviewLayer>,
    device: Retained<AVCaptureDevice>,
    formats: Vec<FormatEntry>,
    frame_count: Arc<AtomicU64>,
    _delegate: Retained<FrameCounter>,
    _queue: DispatchRetained<DispatchQueue>,
}

impl CaptureEngine {
    pub fn open(device_id: &str) -> Result<Self, String> {
        let device = find_video_device(device_id)
            .ok_or_else(|| format!("video device {device_id} not found"))?;

        let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
            .map_err(|error| error.localizedDescription().to_string())?;

        let session = unsafe { AVCaptureSession::new() };
        let output = unsafe { AVCaptureVideoDataOutput::new() };
        unsafe {
            output.setAlwaysDiscardsLateVideoFrames(true);
        }

        let frame_count = Arc::new(AtomicU64::new(0));
        let delegate = FrameCounter::new(Arc::clone(&frame_count));
        let queue = DispatchQueue::new("dev.cedric.captureview.frames", DispatchQueueAttr::SERIAL);
        unsafe {
            output.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(&queue),
            );
        }

        unsafe {
            session.beginConfiguration();
        }
        if !unsafe { session.canAddInput(&input) } {
            return Err("the capture session refused the video input".to_string());
        }
        unsafe {
            session.addInput(&input);
        }
        if !unsafe { session.canAddOutput(&output) } {
            return Err("the capture session refused the video output".to_string());
        }
        unsafe {
            session.addOutput(&output);
        }
        unsafe {
            session.commitConfiguration();
        }

        let formats = list_formats(&device);
        if let Some(best) = best_format(&formats.iter().map(|f| f.info.clone()).collect::<Vec<_>>()) {
            if let Some(entry) = formats
                .iter()
                .find(|entry| entry.info == best)
            {
                apply_format(&device, &entry.format, best.fps);
            }
        }

        let preview_layer = unsafe { AVCaptureVideoPreviewLayer::layerWithSession(&session) };
        unsafe {
            preview_layer.setVideoGravity(AVLayerVideoGravityResizeAspect.unwrap());
            session.startRunning();
        }

        Ok(Self {
            session,
            device,
            preview_layer,
            formats,
            frame_count,
            _delegate: delegate,
            _queue: queue,
        })
    }

    pub fn attach_to_view(&self, view: &NSView) {
        attach_preview_layer(view, &self.preview_layer);
    }

    pub fn preview_layer(&self) -> &AVCaptureVideoPreviewLayer {
        &self.preview_layer
    }

    pub fn frames(&self) -> u64 {
        self.frame_count.load(Ordering::Relaxed)
    }

    pub fn formats(&self) -> &[FormatEntry] {
        &self.formats
    }

    pub fn set_format(&mut self, index: usize) -> Result<(), String> {
        let entry = self
            .formats
            .get(index)
            .ok_or_else(|| format!("format index {index} out of range"))?;

        unsafe {
            self.device
                .lockForConfiguration()
                .map_err(|error| error.localizedDescription().to_string())?;
            self.device.setActiveFormat(&entry.format);
            self.device
                .setActiveVideoMinFrameDuration(frame_duration(entry.info.fps));
            self.device.unlockForConfiguration();
        }

        Ok(())
    }
}

impl Drop for CaptureEngine {
    fn drop(&mut self) {
        unsafe {
            self.session.stopRunning();
        }
    }
}

fn frame_duration(fps: f64) -> CMTime {
    let timescale = if fps > 0.0 { fps.round() as i32 } else { 30 };
    CMTime {
        value: 1,
        timescale: timescale.max(1),
        flags: CMTimeFlags::Valid,
        epoch: 0,
    }
}

#[allow(deprecated)]
pub fn list_video_devices() -> Vec<VideoDeviceInfo> {
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(AVMediaTypeVideo.unwrap()) };
    let mut all: Vec<(VideoDeviceInfo, bool)> = devices
        .iter()
        .filter(|device| unsafe { device.isConnected() })
        .map(|device| {
            let name = unsafe { device.localizedName() }.to_string();
            let external = is_external_device(&device) || is_probably_external(&name);
            (
                VideoDeviceInfo {
                    unique_id: unsafe { device.uniqueID() }.to_string(),
                    name,
                },
                external,
            )
        })
        .collect();

    if all.iter().any(|(_, external)| *external) {
        all.retain(|(_, external)| *external);
    }
    // Capture cards (names mentioning USB/UVC/capture) come first; virtual
    // cameras and phones after them.
    all.sort_by(|a, b| {
        (!is_probably_external(&a.0.name))
            .cmp(&(!is_probably_external(&b.0.name)))
            .then(a.0.name.cmp(&b.0.name))
    });
    all.into_iter().map(|(info, _)| info).collect()
}

#[allow(deprecated)]
fn is_external_device(device: &AVCaptureDevice) -> bool {
    let device_type = unsafe { device.deviceType() };
    unsafe {
        device_type.isEqualToString(AVCaptureDeviceTypeExternal)
            || device_type.isEqualToString(AVCaptureDeviceTypeExternalUnknown)
    }
}

fn is_probably_external(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("usb") || lower.contains("capture") || lower.contains("uvc")
}

#[allow(deprecated)]
pub fn find_video_device(unique_id: &str) -> Option<Retained<AVCaptureDevice>> {
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(AVMediaTypeVideo.unwrap()) };
    devices.iter().find(|device| {
        let connected = unsafe { device.isConnected() };
        let id = unsafe { device.uniqueID() }.to_string();
        connected && id.as_str() == unique_id
    })
}

pub fn list_formats(device: &AVCaptureDevice) -> Vec<FormatEntry> {
    let mut by_dimensions: HashMap<(i32, i32), FormatEntry> = HashMap::new();

    for format in unsafe { device.formats() }.iter() {
        let description = unsafe { format.formatDescription() };
        let dimensions = unsafe { CMVideoFormatDescriptionGetDimensions(&description) };
        if dimensions.width < 320 || dimensions.height < 240 {
            continue;
        }

        let max_fps = unsafe { format.videoSupportedFrameRateRanges() }
            .iter()
            .map(|range: Retained<AVFrameRateRange>| unsafe { range.maxFrameRate() })
            .fold(0.0_f64, f64::max);
        if max_fps <= 0.0 {
            continue;
        }

        let info = VideoFormatInfo {
            width: dimensions.width,
            height: dimensions.height,
            fps: max_fps,
            description: format!("{}×{}", dimensions.width, dimensions.height),
        };

        match by_dimensions.get(&(dimensions.width, dimensions.height)) {
            Some(existing) if existing.info.fps >= max_fps => {}
            _ => {
                by_dimensions.insert(
                    (dimensions.width, dimensions.height),
                    FormatEntry {
                        info,
                        format: format.clone(),
                    },
                );
            }
        }
    }

    let mut formats: Vec<FormatEntry> = by_dimensions.into_values().collect();
    formats.sort_by(|a, b| {
        b.info
            .width
            .cmp(&a.info.width)
            .then(b.info.height.cmp(&a.info.height))
    });
    formats
}

fn apply_format(device: &AVCaptureDevice, format: &AVCaptureDeviceFormat, fps: f64) {
    unsafe {
        if device.lockForConfiguration().is_ok() {
            device.setActiveFormat(format);
            device.setActiveVideoMinFrameDuration(frame_duration(fps));
            device.unlockForConfiguration();
        }
    }
}

struct FrameCounterIvars {
    count: Arc<AtomicU64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "CVFrameCounter"]
    #[ivars = FrameCounterIvars]
    struct FrameCounter;

    unsafe impl NSObjectProtocol for FrameCounter {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for FrameCounter {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        unsafe fn capture_output(
            &self,
            _output: &AVCaptureOutput,
            _sample_buffer: &CMSampleBuffer,
            _connection: &AVCaptureConnection,
        ) {
            self.ivars().count.fetch_add(1, Ordering::Relaxed);
        }
    }
);

impl FrameCounter {
    fn new(count: Arc<AtomicU64>) -> Retained<Self> {
        let this = Self::alloc();
        let this = this.set_ivars(FrameCounterIvars { count });
        unsafe { msg_send![super(this), init] }
    }
}
