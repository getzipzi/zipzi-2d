use super::{error, Cancellation, Path, RenderCodec, Result, Spec};
use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
use windows::{
    core::{Interface, GUID, HRESULT},
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    },
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, FARPROC, HMODULE},
    System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
};

pub(crate) struct Writer {
    sink: IMFSinkWriter,
    stream: u32,
    spec: Spec,
    // Release the sink before uninitializing Media Foundation and COM.
    media: MediaFoundation,
    _apartment: Apartment,
}

fn failure(e: windows::core::Error) -> zipzi_sdk::Status {
    error("ENCODER_FAILED", &e.to_string())
}

fn pair(left: u32, right: u32) -> u64 {
    (u64::from(left) << 32) | u64::from(right)
}

impl Writer {
    pub fn new(path: &Path, spec: Spec) -> Result<Self> {
        let apartment = Apartment::new()?;
        let media = MediaFoundation::new()?;
        let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // Both the sink and its media types are configured on this worker's COM
        // apartment. Pointers are either live attributes or null optional values.
        unsafe {
            let mut raw = ptr::null_mut();
            (media.create_attributes)(&mut raw, 2)
                .ok()
                .map_err(failure)?;
            let attributes = adopt_com::<IMFAttributes>(raw)?;
            attributes
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(failure)?;
            attributes
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(failure)?;
            (media.create_sink)(
                path.as_ptr(),
                ptr::null_mut(),
                attributes.as_raw(),
                &mut raw,
            )
            .ok()
            .map_err(failure)?;
            let sink = adopt_com::<IMFSinkWriter>(raw)?;
            let (codec, profile) = match spec.codec {
                RenderCodec::H264 => (MFVideoFormat_H264, eAVEncH264VProfile_High.0 as u32),
                RenderCodec::Hevc => (MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_8.0 as u32),
            };
            let output = media.media_type(spec, &codec)?;
            output
                .SetUINT32(&MF_MT_MPEG2_PROFILE, profile)
                .map_err(failure)?;
            output
                .SetUINT32(&MF_MT_AVG_BITRATE, spec.bitrate)
                .map_err(failure)?;
            let stream = sink.AddStream(&output).map_err(failure)?;
            let input = media.media_type(spec, &MFVideoFormat_NV12)?;
            input
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, spec.width)
                .map_err(failure)?;
            input
                .SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)
                .map_err(failure)?;
            input
                .SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)
                .map_err(failure)?;
            input
                .SetUINT32(&MF_MT_SAMPLE_SIZE, buffer_size(spec.nv12_len()?)?)
                .map_err(failure)?;
            sink.SetInputMediaType(stream, &input, None::<&IMFAttributes>)
                .map_err(failure)?;
            sink.BeginWriting().map_err(failure)?;
            Ok(Self {
                sink,
                stream,
                spec,
                media,
                _apartment: apartment,
            })
        }
    }

    fn timestamp(&self, frame: u64) -> Result<i64> {
        let num = u128::from(self.spec.fps.num);
        let ticks = u128::from(frame) * u128::from(self.spec.fps.den) * 10_000_000;
        i64::try_from((ticks + num / 2) / num).map_err(|_| {
            error(
                "ENCODER_CONFIGURATION",
                "Presentation timestamp exceeds the Media Foundation time base",
            )
        })
    }

    pub fn append(&mut self, bytes: &[u8], frame: u32, cancel: &Cancellation) -> Result<()> {
        cancel.check()?;
        let length = buffer_size(bytes.len())?;
        let time = self.timestamp(u64::from(frame))?;
        let duration = self.timestamp(u64::from(frame) + 1)? - time;
        if duration == 0 {
            return Err(error(
                "ENCODER_CONFIGURATION",
                "Frame rate exceeds the Media Foundation time base",
            ));
        }
        // An allocated memory buffer has enough space for bytes; it is locked
        // until the copy finishes and transferred to the sample after unlocking.
        unsafe {
            let mut raw = ptr::null_mut();
            (self.media.create_buffer)(length, &mut raw)
                .ok()
                .map_err(failure)?;
            let buffer = adopt_com::<IMFMediaBuffer>(raw)?;
            let mut data = ptr::null_mut();
            buffer.Lock(&mut data, None, None).map_err(failure)?;
            if data.is_null() {
                buffer.Unlock().map_err(failure)?;
                return Err(error(
                    "ENCODER_FAILED",
                    "Media Foundation video buffer has no memory",
                ));
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            buffer.Unlock().map_err(failure)?;
            buffer.SetCurrentLength(length).map_err(failure)?;
            (self.media.create_sample)(&mut raw).ok().map_err(failure)?;
            let sample = adopt_com::<IMFSample>(raw)?;
            sample.AddBuffer(&buffer).map_err(failure)?;
            sample.SetSampleTime(time).map_err(failure)?;
            sample.SetSampleDuration(duration).map_err(failure)?;
            self.sink.WriteSample(self.stream, &sample).map_err(failure)
        }
    }

    pub fn finish(self, _count: u32, cancel: &Cancellation) -> Result<()> {
        cancel.check()?;
        // Synchronous Sink Writer Finalize drains all accepted samples and
        // closes the container before it returns.
        unsafe { self.sink.Finalize() }.map_err(failure)
    }
}

fn buffer_size(length: usize) -> Result<u32> {
    u32::try_from(length).map_err(|_| {
        error(
            "ENCODER_CONFIGURATION",
            "NV12 frame exceeds a Media Foundation buffer",
        )
    })
}

unsafe fn adopt_com<T: Interface>(raw: *mut c_void) -> Result<T> {
    if raw.is_null() {
        Err(error(
            "ENCODER_FAILED",
            "Media Foundation returned an empty interface",
        ))
    } else {
        // The caller received one owned reference of interface T.
        Ok(unsafe { T::from_raw(raw) })
    }
}

struct Apartment;

impl Apartment {
    fn new() -> Result<Self> {
        // Runtime workers are ordinary threads and release this apartment on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(failure)?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

type CreateSink =
    unsafe extern "system" fn(*const u16, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type CreateInterface = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;

struct MediaFoundation {
    create_sink: CreateSink,
    create_attributes: CreateAttributes,
    create_buffer: CreateBuffer,
    create_media_type: CreateInterface,
    create_sample: CreateInterface,
    shutdown: Shutdown,
    _platform: Library,
    _readwrite: Library,
}

impl MediaFoundation {
    fn new() -> Result<Self> {
        let platform = Library::system("mfplat.dll")?;
        let readwrite = Library::system("mfreadwrite.dll")?;
        // Resolve each symbol from its documented system library with the
        // matching Windows ABI. Keep the libraries alive with the function pointers.
        unsafe {
            let create_sink = std::mem::transmute::<FARPROC, CreateSink>(
                readwrite.symbol(c"MFCreateSinkWriterFromURL")?,
            );
            let create_attributes = std::mem::transmute::<FARPROC, CreateAttributes>(
                platform.symbol(c"MFCreateAttributes")?,
            );
            let create_buffer = std::mem::transmute::<FARPROC, CreateBuffer>(
                platform.symbol(c"MFCreateMemoryBuffer")?,
            );
            let create_media_type = std::mem::transmute::<FARPROC, CreateInterface>(
                platform.symbol(c"MFCreateMediaType")?,
            );
            let create_sample = std::mem::transmute::<FARPROC, CreateInterface>(
                platform.symbol(c"MFCreateSample")?,
            );
            let startup = std::mem::transmute::<FARPROC, Startup>(platform.symbol(c"MFStartup")?);
            let shutdown =
                std::mem::transmute::<FARPROC, Shutdown>(platform.symbol(c"MFShutdown")?);
            startup(MF_VERSION, MFSTARTUP_FULL).ok().map_err(failure)?;
            Ok(Self {
                create_sink,
                create_attributes,
                create_buffer,
                create_media_type,
                create_sample,
                shutdown,
                _platform: platform,
                _readwrite: readwrite,
            })
        }
    }

    fn media_type(&self, spec: Spec, codec: &GUID) -> Result<IMFMediaType> {
        // All values match the declared Media Foundation attribute types.
        unsafe {
            let mut raw = ptr::null_mut();
            (self.create_media_type)(&mut raw).ok().map_err(failure)?;
            let media = adopt_com::<IMFMediaType>(raw)?;
            media
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(failure)?;
            media.SetGUID(&MF_MT_SUBTYPE, codec).map_err(failure)?;
            for (key, value) in [
                (MF_MT_FRAME_SIZE, pair(spec.width, spec.height)),
                (MF_MT_FRAME_RATE, pair(spec.fps.num, spec.fps.den)),
                (MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1)),
            ] {
                media.SetUINT64(&key, value).map_err(failure)?;
            }
            for (key, value) in [
                (MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0),
                (MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0),
                (MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_sRGB.0),
                (MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0),
                (MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
                (MF_MT_VIDEO_CHROMA_SITING, MFVideoChromaSubsampling_MPEG1.0),
            ] {
                media.SetUINT32(&key, value as u32).map_err(failure)?;
            }
            Ok(media)
        }
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        let _ = unsafe { (self.shutdown)() };
    }
}

struct Library(HMODULE);

impl Library {
    fn system(name: &str) -> Result<Self> {
        let name_wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        // Restrict this optional platform dependency to the Windows system directory.
        let library = unsafe {
            LoadLibraryExW(
                name_wide.as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if library.is_null() {
            return Err(error(
                "ENCODER_UNAVAILABLE",
                &format!("Windows system media library {name} is unavailable"),
            ));
        }
        Ok(Self(library))
    }

    fn symbol(&self, name: &std::ffi::CStr) -> Result<FARPROC> {
        let symbol = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) };
        if symbol.is_none() {
            return Err(error(
                "ENCODER_UNAVAILABLE",
                &format!(
                    "Windows media function {} is unavailable",
                    name.to_string_lossy()
                ),
            ));
        }
        Ok(symbol)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::PCWSTR;
    use zipzi_contract::render_export::RenderRate;

    #[test]
    #[ignore = "requires the Windows Media Foundation H.264 encoder and decoder"]
    fn native_h264_movie_round_trip() {
        round_trip(RenderCodec::H264);
    }

    #[test]
    #[ignore = "requires the Windows Media Foundation HEVC encoder and decoder"]
    fn native_hevc_movie_round_trip() {
        round_trip(RenderCodec::Hevc);
    }

    fn display_size(format: &IMFMediaType) -> u64 {
        // HEVC decoders can pad the surface to a coding block boundary. The
        // aperture describes the image the player presents from that surface.
        unsafe {
            for key in [MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE] {
                let mut bytes = [0; std::mem::size_of::<MFVideoArea>()];
                let mut size = 0;
                if format.GetBlob(&key, &mut bytes, Some(&mut size)).is_ok() {
                    assert_eq!(size as usize, bytes.len());
                    // MFVideoArea contains only integer fields and can be unaligned.
                    let area = ptr::read_unaligned(bytes.as_ptr().cast::<MFVideoArea>());
                    assert_eq!((area.OffsetX.value, area.OffsetY.value), (0, 0));
                    assert_eq!((area.OffsetX.fract, area.OffsetY.fract), (0, 0));
                    return pair(
                        u32::try_from(area.Area.cx).unwrap(),
                        u32::try_from(area.Area.cy).unwrap(),
                    );
                }
            }
            format.GetUINT64(&MF_MT_FRAME_SIZE).unwrap()
        }
    }

    fn round_trip(codec: RenderCodec) {
        let spec = Spec {
            width: 320,
            height: 240,
            fps: RenderRate {
                num: 24000,
                den: 1001,
            },
            codec,
            bitrate: 1_000_000,
            background: [0; 3],
        };
        const LUMA: [u8; 10] = [32, 32, 32, 100, 100, 100, 100, 200, 200, 200];
        let cancel = Cancellation::default();
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("测试.mp4");
        let stage = zipzi_project::StagedExport::new(&destination, || Ok(())).unwrap();
        let mut writer = Writer::new(&stage.payload(), spec).unwrap();
        let mut pixels = vec![128; spec.nv12_len().unwrap()];
        let luma_size = (spec.width * spec.height) as usize;
        for (index, luma) in LUMA.into_iter().enumerate() {
            pixels[..luma_size].fill(luma);
            writer.append(&pixels, index as u32, &cancel).unwrap();
        }
        writer.finish(LUMA.len() as u32, &cancel).unwrap();
        stage.publish(false, |_, _| Ok(()), || Ok(())).unwrap();

        let _apartment = Apartment::new().unwrap();
        let _media = MediaFoundation::new().unwrap();
        let path: Vec<_> = destination
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        // Decode the published file through a separate source reader. All
        // pointers are valid out parameters or optional null arguments.
        unsafe {
            let reader =
                MFCreateSourceReaderFromURL(PCWSTR(path.as_ptr()), None::<&IMFAttributes>).unwrap();
            let format = MFCreateMediaType().unwrap();
            format
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .unwrap();
            format.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).unwrap();
            reader.SetCurrentMediaType(stream, None, &format).unwrap();

            let mut count = 0;
            let mut end = None;
            for _ in 0..64 {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                reader
                    .ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut time),
                        Some(&mut sample),
                    )
                    .unwrap();
                assert_eq!(flags & MF_SOURCE_READERF_ERROR.0 as u32, 0);
                if let Some(sample) = sample {
                    if count == 0 {
                        let decoded = reader.GetCurrentMediaType(stream).unwrap();
                        assert_eq!(decoded.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFVideoFormat_NV12);
                        assert_eq!(display_size(&decoded), pair(spec.width, spec.height));
                    }
                    let luma = LUMA[count];
                    let expected = count as i64 * 1001 * 10_000_000 / 24_000;
                    assert!(
                        time.abs_diff(expected) <= 10_000,
                        "frame {count}: PTS {time}"
                    );
                    let buffer = sample.ConvertToContiguousBuffer().unwrap();
                    let (mut bytes, mut length) = (ptr::null_mut(), 0);
                    buffer.Lock(&mut bytes, None, Some(&mut length)).unwrap();
                    let actual = (!bytes.is_null() && length > 0).then(|| *bytes);
                    buffer.Unlock().unwrap();
                    assert!(
                        actual.unwrap().abs_diff(luma) <= 12,
                        "frame {count}: luma {actual:?}"
                    );
                    end = Some(time + sample.GetSampleDuration().unwrap());
                    count += 1;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    assert_eq!(count, LUMA.len());
                    let expected = LUMA.len() as i64 * 1001 * 10_000_000 / 24_000;
                    assert!(end.unwrap().abs_diff(expected) <= 10_000, "end PTS {end:?}");
                    return;
                }
            }
            panic!("source reader did not reach the end of the movie");
        }
    }
}
