//! h264 through VideoToolbox: a `VTDecompressionSession` per DESCRIPTION, fed one access unit at
//! a time and drained before `decode` returns, into 32BGRA pixel buffers copied out as RGBA.
//!
//! The only module with unsafe code: every VideoToolbox and CoreMedia binding is unsafe.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::Mutex;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionCreateFromH264ParameterSets, kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{
    CVImageBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord, VTDecompressionSession,
};

use crate::avcc::Avcc;
use crate::{Error, Picture};

/// What the output callback hands back for the frame being decoded.
#[derive(Default)]
struct Output {
    status: i32,
    image: Option<CFRetained<CVImageBuffer>>,
}

pub(crate) struct Session {
    session: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
    /// Boxed so its address, the callback's refcon, stays put while the session lives.
    output: Box<Mutex<Output>>,
    /// Pictures shown in a surface so far, each one's frame id.
    #[cfg_attr(
        not(feature = "surface"),
        allow(dead_code, reason = "counted only when pictures go to a surface")
    )]
    shown: u64,
}

// SAFETY: the session and format description are CF objects, safe to use from any thread one at
// a time; `Session` is only used through `&mut`, and the output slot is behind a mutex.
unsafe impl Send for Session {}

/// Sessions open now ([`crate::live_sessions`]).
static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn live() -> usize {
    LIVE.load(std::sync::atomic::Ordering::SeqCst)
}

fn check(what: &'static str, status: i32) -> Result<(), Error> {
    if status == 0 {
        Ok(())
    } else {
        Err(Error::Platform { what, status })
    }
}

impl Session {
    pub fn new(avcc: &Avcc, target: crate::Target<'_>) -> Result<Session, Error> {
        let sets = avcc.sps.iter().chain(&avcc.pps).collect::<Vec<_>>();
        let mut pointers = sets
            .iter()
            .map(|s| NonNull::new(s.as_ptr().cast_mut()).expect("a Vec's pointer is non-null"))
            .collect::<Vec<_>>();
        let mut sizes = sets.iter().map(|s| s.len()).collect::<Vec<_>>();
        let mut format: *const CMFormatDescription = ptr::null();
        // SAFETY: `pointers` and `sizes` hold `sets.len()` entries, each pointer to that many
        // readable bytes, alive for the call; `format` is a valid out pointer.
        let status = unsafe {
            CMVideoFormatDescriptionCreateFromH264ParameterSets(
                None,
                sets.len(),
                NonNull::new(pointers.as_mut_ptr()).expect("non-null"),
                NonNull::new(sizes.as_mut_ptr()).expect("non-null"),
                avcc.nal_length_size as i32,
                NonNull::from(&mut format),
            )
        };
        check("format description from SPS and PPS", status)?;
        let format = NonNull::new(format.cast_mut()).ok_or(Error::Platform {
            what: "format description",
            status,
        })?;
        // SAFETY: a Create function returned it at +1, and we take that reference.
        let format = unsafe { CFRetained::from_raw(format) };

        // SAFETY: CoreVideo constants, valid for the process's life.
        let (format_key, iosurface_key, metal_key) = unsafe {
            (
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            )
        };
        let attributes = if target.is_some() {
            // For a surface: the decoder's own 4:2:0, in IOSurfaces Metal reads without a copy.
            let nv12 = CFNumber::new_i32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange as i32);
            let iosurface = CFDictionary::<CFString, CFType>::empty();
            CFDictionary::<CFString, CFType>::from_slices(
                &[format_key, iosurface_key, metal_key],
                &[&nv12, &iosurface, CFBoolean::new(true)],
            )
        } else {
            let bgra = CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32);
            CFDictionary::<CFString, CFType>::from_slices(&[format_key], &[&bgra])
        };

        let output = Box::new(Mutex::new(Output::default()));
        let callback = VTDecompressionOutputCallbackRecord {
            decompressionOutputCallback: Some(on_output),
            decompressionOutputRefCon: ptr::from_ref::<Mutex<Output>>(&output).cast_mut().cast(),
        };
        let mut session: *mut VTDecompressionSession = ptr::null_mut();
        // SAFETY: every reference is valid for the call; the callback record is copied by
        // VideoToolbox, and its refcon (the boxed slot) outlives the session (see `Drop`).
        let status = unsafe {
            VTDecompressionSession::create(
                None,
                &format,
                None,
                Some(attributes.as_opaque()),
                &callback,
                NonNull::from(&mut session),
            )
        };
        check("decompression session", status)?;
        let session = NonNull::new(session).ok_or(Error::Platform {
            what: "decompression session",
            status,
        })?;
        // SAFETY: a Create function returned it at +1, and we take that reference.
        let session = unsafe { CFRetained::from_raw(session) };
        LIVE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Session {
            session,
            format,
            output,
            shown: 0,
        })
    }

    /// Decodes one access unit (length-prefixed NAL units, already checked) and waits for it.
    pub fn decode(&mut self, unit: &[u8], target: crate::Target<'_>) -> Result<Option<Picture>, Error> {
        *self.output.lock().expect("output slot") = Output::default();

        let mut block: *mut CMBlockBuffer = ptr::null_mut();
        // SAFETY: a null memory block with the default allocator makes CoreMedia allocate
        // `unit.len()` bytes now (AssureMemoryNow); `block` is a valid out pointer.
        let status = unsafe {
            CMBlockBuffer::create_with_memory_block(
                None,
                ptr::null_mut(),
                unit.len(),
                None,
                ptr::null(),
                0,
                unit.len(),
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            )
        };
        check("block buffer", status)?;
        let block = NonNull::new(block).ok_or(Error::Platform {
            what: "block buffer",
            status,
        })?;
        // SAFETY: created at +1 above.
        let block = unsafe { CFRetained::from_raw(block) };
        // SAFETY: the block holds `unit.len()` bytes and `unit` is that long and readable.
        let status = unsafe {
            CMBlockBuffer::replace_data_bytes(
                NonNull::new(unit.as_ptr().cast_mut().cast()).expect("non-null"),
                &block,
                0,
                unit.len(),
            )
        };
        check("copy into block buffer", status)?;

        let size = unit.len();
        let mut sample: *mut CMSampleBuffer = ptr::null_mut();
        // SAFETY: one sample of `size` bytes, no timing; every pointer is valid for the call.
        let status = unsafe {
            CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&self.format),
                1,
                0,
                ptr::null(),
                1,
                &size,
                NonNull::from(&mut sample),
            )
        };
        check("sample buffer", status)?;
        let sample = NonNull::new(sample).ok_or(Error::Platform {
            what: "sample buffer",
            status,
        })?;
        // SAFETY: created at +1 above.
        let sample = unsafe { CFRetained::from_raw(sample) };

        let mut info = VTDecodeInfoFlags(0);
        // SAFETY: no async flag, so the callback runs before this returns; the wait below covers
        // a decoder that queues anyway. `info` is a valid out pointer.
        let status = unsafe {
            let status =
                self.session
                    .decode_frame(&sample, VTDecodeFrameFlags(0), ptr::null_mut(), &mut info);
            let waited = self.session.wait_for_asynchronous_frames();
            if status == 0 { waited } else { status }
        };
        check("decode", status)?;

        let output = std::mem::take(&mut *self.output.lock().expect("output slot"));
        check("decode output", output.status)?;
        // A frame the decoder dropped: no picture, and no error.
        let Some(image) = output.image else {
            return Ok(None);
        };
        match target {
            None => to_rgba(&image).map(Some),
            #[cfg(feature = "surface")]
            Some(surface) => {
                let (width, height) = (
                    CVPixelBufferGetWidth(&image) as u32,
                    CVPixelBufferGetHeight(&image) as u32,
                );
                crate::frame::check_size(width, height)?;
                // SAFETY: a live pixel buffer the decoder has finished writing (the decode
                // above waited for it). VideoToolbox never writes a buffer again while it is
                // retained, and nothing here writes to it: the surface's retain keeps it
                // unchanged until the GPU is done with it.
                let buffer = unsafe {
                    rune::native_surface::macos::PixelBuffer::from_raw(
                        CFRetained::as_ptr(&image).as_ptr().cast(),
                    )
                }
                .map_err(|_| Error::Platform {
                    what: "pixel buffer for the surface",
                    status: 0,
                })?;
                self.shown += 1;
                surface.push(buffer, self.shown).map_err(|_| Error::Platform {
                    what: "show a picture",
                    status: 0,
                })?;
                Ok(Some(Picture {
                    width,
                    height,
                    rgba: Vec::new(),
                }))
            }
            #[cfg(not(feature = "surface"))]
            Some(never) => match *never {},
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: invalidating stops all callbacks, so the boxed refcon can be freed after it.
        unsafe { self.session.invalidate() };
        LIVE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

unsafe extern "C-unwind" fn on_output(
    refcon: *mut c_void,
    _frame_refcon: *mut c_void,
    status: i32,
    _info: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    _pts: CMTime,
    _duration: CMTime,
) {
    // SAFETY: the refcon is the session's boxed slot, alive until the session is invalidated.
    let slot = unsafe { &*refcon.cast::<Mutex<Output>>() };
    let Ok(mut out) = slot.lock() else { return };
    out.status = status;
    // SAFETY: VideoToolbox passes the buffer at +0; retaining keeps it past this callback.
    out.image = NonNull::new(image).map(|image| unsafe { CFRetained::retain(image) });
}

/// Copies a locked 32BGRA pixel buffer out as tightly packed RGBA.
fn to_rgba(image: &CVImageBuffer) -> Result<Picture, Error> {
    if CVPixelBufferGetPixelFormatType(image) != kCVPixelFormatType_32BGRA {
        return Err(Error::Platform {
            what: "pixel format is not 32BGRA",
            status: 0,
        });
    }
    let width = CVPixelBufferGetWidth(image);
    let height = CVPixelBufferGetHeight(image);
    let lock = CVPixelBufferLockFlags::ReadOnly;
    // SAFETY: a valid pixel buffer; unlocked below with the same flags.
    check("lock pixel buffer", unsafe {
        CVPixelBufferLockBaseAddress(image, lock)
    })?;
    let stride = CVPixelBufferGetBytesPerRow(image);
    let base = CVPixelBufferGetBaseAddress(image).cast::<u8>();
    let result = if base.is_null() || stride < width * 4 {
        Err(Error::Platform {
            what: "pixel buffer layout",
            status: 0,
        })
    } else {
        // SAFETY: while locked, the base address points to `height` rows of `stride` bytes.
        let bgra = unsafe { std::slice::from_raw_parts(base, stride * height) };
        let mut rgba = vec![0u8; width * height * 4];
        for (src, dst) in bgra.chunks_exact(stride).zip(rgba.chunks_exact_mut(width * 4)) {
            let (src, _) = src[..width * 4].as_chunks::<4>();
            let (dst, _) = dst.as_chunks_mut::<4>();
            for (s, d) in src.iter().zip(dst) {
                *d = [s[2], s[1], s[0], s[3]];
            }
        }
        Ok(rgba)
    };
    // SAFETY: locked above with these flags.
    unsafe { CVPixelBufferUnlockBaseAddress(image, lock) };
    Ok(Picture {
        width: width as u32,
        height: height as u32,
        rgba: result?,
    })
}
