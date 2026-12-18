use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_av_foundation::{
    AVFrameRateRange, AVMediaTypeVideo, AVCaptureConnection, AVCaptureDevice,
    AVCaptureDeviceFormat, AVCaptureDeviceInput, AVCaptureOutput, AVCaptureSession,
    AVCaptureVideoDataOutput, AVCaptureVideoDataOutputSampleBufferDelegate,
    AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspect,
};
#[allow(deprecated)]
use objc2_av_foundation::AVCaptureDeviceTypeExternalUnknown;
use objc2_core_media::{CMVideoFormatDescriptionGetDimensions, CMSampleBuffer, CMTime};
use objc2_foundation::NSObject;
use objc2_foundation::NSObjectProtocol;

use crate::model::{VideoDeviceInfo, VideoFormatInfo};
use crate::preview_view::attach_preview_layer;

const FOURCC_MJPG: u32 = 0x4D4A5047; // 'MJPG'
const FOURCC_JPEG: u32 = 0x6A706567; // 'jpeg'

pub struct FormatEntry {
    pub info: VideoFormatInfo,
    pub format: Retained<AVCaptureDeviceFormat>,
    min_duration: CMTime,
    compressed: bool,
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
        let queue = DispatchQueue::new("net.lastsector.inlet.frames", DispatchQueueAttr::SERIAL);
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
            unsafe { session.commitConfiguration() };
            return Err("the capture session refused the video input".to_string());
        }
        unsafe {
            session.addInput(&input);
        }
        if !unsafe { session.canAddOutput(&output) } {
            unsafe { session.commitConfiguration() };
            return Err("the capture session refused the video output".to_string());
        }
        unsafe {
            session.addOutput(&output);
            session.commitConfiguration();
        }

        let formats = list_formats(&device);
        // Apply the best advertised mode up front; the app reads the actual
        // negotiated format back so the UI never lies about what is running.
        if let Some(best) = formats.first() {
            let _ = apply_format(&device, best);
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
        apply_format(&self.device, entry)
    }

    /// Reads back the format AVFoundation actually negotiated, so the UI can
    /// show reality (e.g. 30 fps on a USB 2.0 hub) instead of the request.
    pub fn active_format(&self) -> VideoFormatInfo {
        let format = unsafe { self.device.activeFormat() };
        let description = unsafe { format.formatDescription() };
        let dimensions = unsafe { CMVideoFormatDescriptionGetDimensions(&description) };
        let duration = unsafe { self.device.activeVideoMinFrameDuration() };
        let fps = fps_from_duration(duration)
            .or_else(|| self.formats.first().map(|entry| entry.info.fps))
            .unwrap_or(0.0);

        VideoFormatInfo {
            width: dimensions.width,
            height: dimensions.height,
            fps,
            description: format!("{}×{}", dimensions.width, dimensions.height),
        }
    }
}

impl Drop for CaptureEngine {
    fn drop(&mut self) {
        unsafe {
            self.session.stopRunning();
        }
    }
}

fn apply_format(device: &AVCaptureDevice, entry: &FormatEntry) -> Result<(), String> {
    unsafe {
        device
            .lockForConfiguration()
            .map_err(|error| error.localizedDescription().to_string())?;
        device.setActiveFormat(&entry.format);
        // Exact duration as advertised by the device (1001/60000 for 59.94),
        // never a rounded 1/60 which AVFoundation rejects.
        device.setActiveVideoMinFrameDuration(entry.min_duration);
        device.unlockForConfiguration();
    }
    Ok(())
}

pub fn fps_from_duration(duration: CMTime) -> Option<f64> {
    if duration.value != 0 && duration.timescale != 0 {
        Some(f64::from(duration.timescale) / duration.value as f64)
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct RateRange {
    min_fps: f64,
    max_fps: f64,
    min_duration: CMTime,
    max_duration: CMTime,
}

/// Expands the advertised frame-rate ranges into selectable options. Each
/// option carries the exact CMTime advertised for that rate.
fn pick_rate_options(ranges: &[RateRange]) -> Vec<(f64, CMTime)> {
    let mut options: Vec<(f64, CMTime)> = Vec::new();
    for range in ranges {
        for (fps, duration) in [
            (range.max_fps, range.min_duration),
            (range.min_fps, range.max_duration),
        ] {
            if fps <= 0.0 || options.iter().any(|(seen, _)| (seen - fps).abs() < 0.01) {
                continue;
            }
            options.push((fps, duration));
        }
    }
    options
}

#[derive(Clone, Copy)]
struct FormatChoice {
    fps: f64,
    compressed: bool,
}

/// When two entries describe the same resolution and frame rate, prefer the
/// compressed one: on USB 2.0 an uncompressed 1080p60 stream does not fit.
fn prefer_candidate(current: FormatChoice, candidate: FormatChoice) -> bool {
    if candidate.fps > current.fps + 0.01 {
        return true;
    }
    (candidate.fps - current.fps).abs() <= 0.01 && candidate.compressed && !current.compressed
}

fn is_compressed(sub_type: u32) -> bool {
    sub_type == FOURCC_MJPG || sub_type == FOURCC_JPEG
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
    unsafe { device_type.isEqualToString(AVCaptureDeviceTypeExternalUnknown) }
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
    let mut entries: Vec<FormatEntry> = Vec::new();

    for format in unsafe { device.formats() }.iter() {
        let description = unsafe { format.formatDescription() };
        let dimensions = unsafe { CMVideoFormatDescriptionGetDimensions(&description) };
        if dimensions.width < 320 || dimensions.height < 240 {
            continue;
        }
        let compressed = is_compressed(unsafe { description.media_sub_type() });

        let ranges: Vec<RateRange> = unsafe { format.videoSupportedFrameRateRanges() }
            .iter()
            .filter_map(|range: Retained<AVFrameRateRange>| {
                let min_fps = unsafe { range.minFrameRate() };
                let max_fps = unsafe { range.maxFrameRate() };
                (max_fps > 0.0).then(|| RateRange {
                    min_fps,
                    max_fps,
                    min_duration: unsafe { range.minFrameDuration() },
                    max_duration: unsafe { range.maxFrameDuration() },
                })
            })
            .collect();

        for (fps, min_duration) in pick_rate_options(&ranges) {
            let candidate = FormatChoice { fps, compressed };
            let existing = entries.iter().position(|entry| {
                entry.info.width == dimensions.width
                    && entry.info.height == dimensions.height
                    && (entry.info.fps - fps).abs() < 0.01
            });

            match existing {
                Some(index) => {
                    let current = FormatChoice {
                        fps: entries[index].info.fps,
                        compressed: entries[index].compressed,
                    };
                    if prefer_candidate(current, candidate) {
                        entries[index] = FormatEntry {
                            info: VideoFormatInfo {
                                width: dimensions.width,
                                height: dimensions.height,
                                fps,
                                description: format!(
                                    "{}×{}",
                                    dimensions.width, dimensions.height
                                ),
                            },
                            format: format.clone(),
                            min_duration,
                            compressed,
                        };
                    }
                }
                None => entries.push(FormatEntry {
                    info: VideoFormatInfo {
                        width: dimensions.width,
                        height: dimensions.height,
                        fps,
                        description: format!("{}×{}", dimensions.width, dimensions.height),
                    },
                    format: format.clone(),
                    min_duration,
                    compressed,
                }),
            }
        }
    }

    entries.sort_by(|a, b| {
        b.info
            .width
            .cmp(&a.info.width)
            .then(b.info.height.cmp(&a.info.height))
            .then(b.info.fps.partial_cmp(&a.info.fps).unwrap_or(std::cmp::Ordering::Equal))
    });
    entries
}

struct FrameCounterIvars {
    count: Arc<AtomicU64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "InletFrameCounter"]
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

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_media::CMTimeFlags;

    fn time(value: i64, timescale: i32) -> CMTime {
        CMTime {
            value,
            timescale,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        }
    }

    #[test]
    fn fractional_frame_rate_keeps_the_advertised_duration() {
        let ranges = [RateRange {
            min_fps: 59.94,
            max_fps: 59.94,
            min_duration: time(1001, 60_000),
            max_duration: time(1001, 60_000),
        }];

        let options = pick_rate_options(&ranges);

        assert_eq!(options.len(), 1);
        assert_eq!(options[0].0, 59.94);
        let duration = options[0].1;
        let value = duration.value;
        let timescale = duration.timescale;
        assert_eq!(value, 1001);
        assert_eq!(timescale, 60_000);
    }

    #[test]
    fn range_exposes_both_min_and_max_rates() {
        let ranges = [RateRange {
            min_fps: 30.0,
            max_fps: 60.0,
            min_duration: time(1001, 60_000),
            max_duration: time(1, 30),
        }];

        let options = pick_rate_options(&ranges);

        assert_eq!(options.len(), 2);
        assert_eq!(options[0].0, 60.0);
        assert_eq!(options[1].0, 30.0);
        let duration = options[1].1;
        let timescale = duration.timescale;
        assert_eq!(timescale, 30);
    }

    #[test]
    fn fps_from_duration_reads_fractional_rates() {
        let fps = fps_from_duration(time(1001, 60_000)).unwrap();
        assert!((fps - 59.94).abs() < 0.001);
    }

    #[test]
    fn compressed_format_wins_a_tie_on_frame_rate() {
        let uncompressed = FormatChoice {
            fps: 60.0,
            compressed: false,
        };
        let mjpeg = FormatChoice {
            fps: 60.0,
            compressed: true,
        };

        assert!(prefer_candidate(uncompressed, mjpeg));
        assert!(!prefer_candidate(mjpeg, uncompressed));
    }

    #[test]
    fn higher_frame_rate_wins_over_compression() {
        let mjpeg = FormatChoice {
            fps: 30.0,
            compressed: true,
        };
        let uncompressed = FormatChoice {
            fps: 60.0,
            compressed: false,
        };

        assert!(prefer_candidate(mjpeg, uncompressed));
    }
}
