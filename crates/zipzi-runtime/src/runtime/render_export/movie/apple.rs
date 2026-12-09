use super::{error, Cancellation, Path, RenderCodec, Result, Spec};
use block2::RcBlock;
use objc2::{
    rc::{autoreleasepool, Retained},
    runtime::AnyObject,
};
use objc2_av_foundation::*;
use objc2_core_foundation::CFRetained;
use objc2_core_media::CMTime;
use objc2_core_video::*;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use std::{
    ptr::{self, NonNull},
    sync::mpsc,
    thread,
    time::Duration,
};

pub(crate) struct Writer {
    asset: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    spec: Spec,
    timescale: i32,
}

fn encoder_error(message: &str) -> zipzi_sdk::Status {
    error("ENCODER_FAILED", message)
}

fn symbol<T>(key: Option<&'static T>) -> Result<&'static T> {
    key.ok_or_else(|| {
        error(
            "ENCODER_UNAVAILABLE",
            "Required AVFoundation setting is unavailable",
        )
    })
}

impl Writer {
    pub fn new(path: &Path, spec: Spec) -> Result<Self> {
        let timescale = i32::try_from(spec.fps.num)
            .map_err(|_| encoder_error("Frame rate exceeds the AVFoundation time scale"))?;
        autoreleasepool(|_| {
            let url = NSURL::from_path(path, false, None)
                .ok_or_else(|| encoder_error("Cannot represent the output path as a file URL"))?;
            // All dictionaries below use the documented NSString keys and value types.
            unsafe {
                let media = symbol(AVMediaTypeVideo)?;
                let codec = symbol(match spec.codec {
                    RenderCodec::H264 => AVVideoCodecTypeH264,
                    RenderCodec::Hevc => AVVideoCodecTypeHEVC,
                })?;
                let asset = AVAssetWriter::assetWriterWithURL_fileType_error(
                    &url,
                    symbol(AVFileTypeMPEG4)?,
                )
                .map_err(|e| encoder_error(&e.localizedDescription().to_string()))?;
                // The movie header and its video track must represent the same
                // rational endpoint. The default movie clock rounds NTSC durations.
                asset.setMovieTimeScale(timescale);
                let width = NSNumber::new_u32(spec.width);
                let height = NSNumber::new_u32(spec.height);
                let bitrate = NSNumber::new_u32(spec.bitrate);
                let fps = NSNumber::new_f64(f64::from(spec.fps.num) / f64::from(spec.fps.den));
                let mut compression_keys = vec![
                    symbol(AVVideoAverageBitRateKey)?,
                    symbol(AVVideoExpectedSourceFrameRateKey)?,
                ];
                let mut compression_values: Vec<&AnyObject> = vec![&bitrate, &fps];
                if spec.codec == RenderCodec::H264 {
                    compression_keys.push(symbol(AVVideoProfileLevelKey)?);
                    compression_values.push(symbol(AVVideoProfileLevelH264HighAutoLevel)?);
                }
                let compression = NSDictionary::from_slices(&compression_keys, &compression_values);
                let color = NSDictionary::from_slices(
                    &[
                        symbol(AVVideoColorPrimariesKey)?,
                        symbol(AVVideoTransferFunctionKey)?,
                        symbol(AVVideoYCbCrMatrixKey)?,
                    ],
                    &[
                        symbol(AVVideoColorPrimaries_ITU_R_709_2)?,
                        // Same IEC_sRGB value as AVVideoTransferFunction_IEC_sRGB,
                        // also available on deployment targets before macOS 15.
                        kCVImageBufferTransferFunction_sRGB.as_ref(),
                        symbol(AVVideoYCbCrMatrix_ITU_R_709_2)?,
                    ],
                );
                let values: [&AnyObject; 5] = [codec, &width, &height, &compression, &color];
                let settings = NSDictionary::from_slices(
                    &[
                        symbol(AVVideoCodecKey)?,
                        symbol(AVVideoWidthKey)?,
                        symbol(AVVideoHeightKey)?,
                        symbol(AVVideoCompressionPropertiesKey)?,
                        symbol(AVVideoColorPropertiesKey)?,
                    ],
                    &values,
                );
                if !asset.canApplyOutputSettings_forMediaType(Some(&settings), media) {
                    return Err(error(
                        "ENCODER_CONFIGURATION",
                        "AVFoundation rejected the requested video settings",
                    ));
                }
                let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                    media,
                    Some(&settings),
                );
                input.setExpectsMediaDataInRealTime(false);
                input.setMediaTimeScale(timescale);
                if !asset.canAddInput(&input) {
                    return Err(encoder_error("AVAssetWriter rejected its video input"));
                }
                asset.addInput(&input);
                let pixel_format =
                    NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
                let attributes = NSDictionary::<NSString, AnyObject>::from_slices::<NSString>(
                    &[
                        kCVPixelBufferWidthKey.as_ref(),
                        kCVPixelBufferHeightKey.as_ref(),
                        kCVPixelBufferPixelFormatTypeKey.as_ref(),
                    ],
                    &[&width, &height, &pixel_format],
                );
                let adaptor = AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(&input, Some(&attributes));
                let writer = Self {
                    asset,
                    input,
                    adaptor,
                    spec,
                    timescale,
                };
                if !writer.asset.startWriting() {
                    return Err(writer.failure("Cannot start the MP4 writer"));
                }
                writer.asset.startSessionAtSourceTime(writer.timestamp(0)?);
                Ok(writer)
            }
        })
    }

    fn timestamp(&self, frame: u32) -> Result<CMTime> {
        let ticks =
            i64::try_from(u64::from(frame) * u64::from(self.spec.fps.den)).map_err(|_| {
                encoder_error("Presentation timestamp exceeds the AVFoundation time base")
            })?;
        // CMTime needs a positive timescale, checked when the writer is initialized.
        Ok(unsafe { CMTime::new(ticks, self.timescale) })
    }

    fn failure(&self, fallback: &str) -> zipzi_sdk::Status {
        // AVAssetWriter.error is queryable in all writer states.
        let message = unsafe { self.asset.error() }.map(|e| e.localizedDescription().to_string());
        encoder_error(message.as_deref().unwrap_or(fallback))
    }

    pub fn append(&mut self, bytes: &[u8], frame: u32, cancel: &Cancellation) -> Result<()> {
        autoreleasepool(|_| {
            // Calls are serialized on the owning worker and input is already attached.
            unsafe {
                while !self.input.isReadyForMoreMediaData() {
                    cancel.check()?;
                    if self.asset.status() != AVAssetWriterStatus::Writing {
                        return Err(self.failure("MP4 writer stopped accepting frames"));
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                cancel.check()?;
                let pool = self
                    .adaptor
                    .pixelBufferPool()
                    .ok_or_else(|| encoder_error("Video pixel buffer pool is unavailable"))?;
                let mut buffer = ptr::null_mut();
                let result =
                    CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut buffer));
                let buffer = NonNull::new(buffer)
                    .filter(|_| result == 0)
                    .ok_or_else(|| {
                        encoder_error(&format!(
                            "Could not allocate a video pixel buffer ({result})"
                        ))
                    })?;
                let buffer = CFRetained::from_raw(buffer);
                copy_nv12(&buffer, bytes, self.spec)?;
                for (key, value) in [
                    (
                        kCVImageBufferColorPrimariesKey,
                        kCVImageBufferColorPrimaries_ITU_R_709_2,
                    ),
                    (
                        kCVImageBufferTransferFunctionKey,
                        kCVImageBufferTransferFunction_sRGB,
                    ),
                    (
                        kCVImageBufferYCbCrMatrixKey,
                        kCVImageBufferYCbCrMatrix_ITU_R_709_2,
                    ),
                    (
                        kCVImageBufferChromaLocationTopFieldKey,
                        kCVImageBufferChromaLocation_Center,
                    ),
                ] {
                    buffer.set_attachment(key, value.as_ref(), CVAttachmentMode::ShouldPropagate);
                }
                if !self
                    .adaptor
                    .appendPixelBuffer_withPresentationTime(&buffer, self.timestamp(frame)?)
                {
                    return Err(self.failure("MP4 writer did not accept the frame"));
                }
                Ok(())
            }
        })
    }

    pub fn finish(self, count: u32, cancel: &Cancellation) -> Result<()> {
        autoreleasepool(|_| {
            cancel.check()?;
            let (sender, receiver) = mpsc::channel();
            let handler = RcBlock::new(move || {
                let _ = sender.send(());
            });
            // The session was started, no append is pending, and the callback
            // only accesses a sendable channel sender.
            unsafe {
                self.asset.endSessionAtSourceTime(self.timestamp(count)?);
                self.input.markAsFinished();
                self.asset.finishWritingWithCompletionHandler(&handler);
            }
            loop {
                match receiver.recv_timeout(Duration::from_millis(20)) {
                    Ok(()) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => cancel.check()?,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(encoder_error("MP4 writer did not report completion"))
                    }
                }
            }
            if unsafe { self.asset.status() } != AVAssetWriterStatus::Completed {
                return Err(self.failure("MP4 writer could not finalize the container"));
            }
            Ok(())
        })
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Cancelling an entered writer closes the private staging output before
        // the job releases it. Finished and failed writers need no transition.
        unsafe {
            if self.asset.status() == AVAssetWriterStatus::Writing {
                self.asset.cancelWriting();
            }
        }
    }
}

fn copy_nv12(buffer: &CVPixelBuffer, bytes: &[u8], spec: Spec) -> Result<()> {
    let width = spec.width as usize;
    let height = spec.height as usize;
    if bytes.len() != spec.nv12_len()? || CVPixelBufferGetPlaneCount(buffer) != 2 {
        return Err(encoder_error("Unexpected video pixel buffer format"));
    }
    let flags = CVPixelBufferLockFlags::empty();
    // The pool handed us a new buffer that has not been submitted to the writer.
    let lock = unsafe { CVPixelBufferLockBaseAddress(buffer, flags) };
    if lock != 0 {
        return Err(encoder_error(&format!(
            "Cannot lock the video pixel buffer ({lock})"
        )));
    }
    let (y, uv) = bytes.split_at(width * height);
    let mut result = Ok(());
    for (plane, source) in [y, uv].into_iter().enumerate() {
        let base = CVPixelBufferGetBaseAddressOfPlane(buffer, plane).cast::<u8>();
        let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
        if base.is_null()
            || stride < width
            || CVPixelBufferGetHeightOfPlane(buffer, plane) != source.len() / width
        {
            result = Err(encoder_error("Unexpected video pixel buffer stride"));
            break;
        }
        for (row, source) in source.chunks_exact(width).enumerate() {
            // Each row fits within the reported stride and is disjoint from source.
            unsafe { ptr::copy_nonoverlapping(source.as_ptr(), base.add(row * stride), width) };
        }
    }
    // Match the flags of the successful lock, including on layout failure.
    let unlock = unsafe { CVPixelBufferUnlockBaseAddress(buffer, flags) };
    result?;
    if unlock != 0 {
        return Err(encoder_error(&format!(
            "Cannot unlock the video pixel buffer ({unlock})"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::render_export::RenderRate;

    #[test]
    #[ignore = "requires the native macOS H.264 encoder"]
    fn movie_header_and_track_use_the_fractional_output_clock() {
        let spec = Spec {
            width: 64,
            height: 64,
            fps: RenderRate {
                num: 24000,
                den: 1001,
            },
            codec: RenderCodec::H264,
            bitrate: 250_000,
            background: [0; 3],
        };
        let cancel = Cancellation::default();
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("fractional.mp4");
        let mut writer = Writer::new(&destination, spec).unwrap();
        let mut pixels = vec![128; spec.nv12_len().unwrap()];
        pixels[..64 * 64].fill(16);
        for index in 0..10 {
            writer.append(&pixels, index, &cancel).unwrap();
        }
        writer.finish(10, &cancel).unwrap();
        let output = std::fs::read(destination).unwrap();
        let movie = child(&output, b"moov");
        let header = child(movie, b"mvhd");
        let media = child(child(movie, b"trak"), b"mdia");
        let descriptions = child(child(child(media, b"minf"), b"stbl"), b"stsd");
        let sample_entry = child(&descriptions[8..], b"avc1");
        let color = child(&sample_entry[78..], b"colr");
        // nclx fields: BT.709 primaries, IEC sRGB transfer, BT.709 matrix, limited range.
        assert_eq!(color, b"nclx\0\x01\0\x0d\0\x01\0");
        for clock in [header, child(media, b"mdhd")] {
            let (timescale, duration) = if clock[0] == 1 {
                (
                    u32::from_be_bytes(clock[20..24].try_into().unwrap()),
                    u64::from_be_bytes(clock[24..32].try_into().unwrap()),
                )
            } else {
                (
                    u32::from_be_bytes(clock[12..16].try_into().unwrap()),
                    u64::from(u32::from_be_bytes(clock[16..20].try_into().unwrap())),
                )
            };
            assert_eq!(u64::from(timescale) * 10 * 1001, duration * 24000);
        }
    }

    fn child<'a>(mut atoms: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
        while atoms.len() >= 8 {
            let size = u32::from_be_bytes(atoms[..4].try_into().unwrap());
            let (header, length) = match size {
                0 => (8, atoms.len()),
                1 => (
                    16,
                    usize::try_from(u64::from_be_bytes(atoms[8..16].try_into().unwrap())).unwrap(),
                ),
                size => (8, size as usize),
            };
            assert!((header..=atoms.len()).contains(&length));
            if &atoms[4..8] == name {
                return &atoms[header..length];
            }
            atoms = &atoms[length..];
        }
        panic!("missing MP4 atom {:?}", std::str::from_utf8(name));
    }
}
