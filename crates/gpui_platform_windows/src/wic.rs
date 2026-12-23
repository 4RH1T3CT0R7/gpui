use anyhow::{Context as _, Result, ensure};
use gpui::ImageDecodeLimits;
use std::ptr;
use windows::{
    Win32::{
        Graphics::{
            Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES},
            Imaging::{
                CLSID_WICImagingFactory, GUID_ContainerFormatGif, GUID_ContainerFormatPng,
                GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
                IWICMetadataQueryReader, IWICPixelFormatInfo, WICBitmapEncoderNoCache,
                WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
            },
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, StructuredStorage::PROPVARIANT},
        UI::Shell::{IStream_Read, IStream_Reset, IStream_Size, SHCreateMemStream},
    },
    core::{Interface as _, PCWSTR, w},
};

/// The first frame of an image and its place on the canvas. Opening one reads only the
/// headers, the pixels are decoded when they are copied.
struct Frame {
    factory: IWICImagingFactory,
    source: IWICBitmapSource,
    width: u32,
    height: u32,
    canvas_width: u32,
    canvas_height: u32,
    left: u32,
    top: u32,
}

impl Frame {
    /// Uses the WIC codecs installed on this machine.
    fn open(bytes: &[u8], limits: ImageDecodeLimits) -> Result<Self> {
        let ImageDecodeLimits {
            max_image_bytes,
            max_frame_bytes,
        } = limits;
        ensure!(
            !bytes.is_empty()
                && bytes.len() as u64 <= max_image_bytes
                && u32::try_from(bytes.len()).is_ok(),
            "invalid clipboard image length"
        );

        // SAFETY: Creating the factory fails unless the caller initialized COM on this
        // thread. All COM objects stay in this apartment. SHCreateMemStream copies the
        // bounded input, and the codecs hold a reference to the stream. Null vendor
        // pointers allow WIC codec selection.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let input = SHCreateMemStream(Some(bytes)).context("creating WIC input stream")?;
            let decoder = factory.CreateDecoderFromStream(
                &input,
                ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            let gif = decoder.GetContainerFormat()? == GUID_ContainerFormatGif;
            let limit = if gif || decoder.GetFrameCount()? > 1 {
                max_frame_bytes
            } else {
                max_image_bytes
            };
            let info: IWICPixelFormatInfo = factory
                .CreateComponentInfo(&frame.GetPixelFormat()?)?
                .cast()?;
            let pixel_bytes = info.GetBitsPerPixel()?.div_ceil(8).max(4);
            ensure!(
                width > 0
                    && height > 0
                    && u64::from(width) * u64::from(height) <= limit / u64::from(pixel_bytes),
                "clipboard image exceeds the decode limit"
            );

            let (canvas_width, canvas_height, left, top) = if gif {
                let screen = decoder.GetMetadataQueryReader()?;
                let descriptor = frame.GetMetadataQueryReader()?;
                (
                    gif_field(&screen, w!("/logscrdesc/Width"))?,
                    gif_field(&screen, w!("/logscrdesc/Height"))?,
                    gif_field(&descriptor, w!("/imgdesc/Left"))?,
                    gif_field(&descriptor, w!("/imgdesc/Top"))?,
                )
            } else {
                (width, height, 0, 0)
            };
            ensure!(
                left <= canvas_width
                    && width <= canvas_width - left
                    && top <= canvas_height
                    && height <= canvas_height - top,
                "invalid GIF frame bounds"
            );
            // WIC and bitmap headers count the bytes of a canvas in 32 bits.
            let area = u64::from(canvas_width) * u64::from(canvas_height);
            ensure!(
                area <= limit.min(u64::from(u32::MAX)) / 4,
                "clipboard canvas exceeds the decode limit"
            );

            Ok(Self {
                source: WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame)?,
                factory,
                width,
                height,
                canvas_width,
                canvas_height,
                left,
                top,
            })
        }
    }

    fn stride(&self) -> usize {
        self.canvas_width as usize * 4
    }

    fn canvas_len(&self) -> usize {
        self.stride() * self.canvas_height as usize
    }

    /// Decodes the frame into a transparent BGRA canvas of `canvas_len` bytes.
    fn copy_pixels(&self, canvas: &mut [u8]) -> Result<()> {
        ensure!(canvas.len() == self.canvas_len(), "wrong canvas length");
        let offset = self.top as usize * self.stride() + self.left as usize * 4;
        // SAFETY: The validated frame fits in the canvas from (left, top) through its
        // final row, and the call finishes before the borrow ends.
        unsafe {
            self.source
                .CopyPixels(ptr::null(), self.stride() as u32, &mut canvas[offset..])?
        };
        Ok(())
    }
}

/// Fails if Windows can't decode the image, which its headers show without decoding it.
pub(crate) fn check_image(bytes: &[u8], limits: ImageDecodeLimits) -> Result<()> {
    Frame::open(bytes, limits).map(drop)
}

/// Encodes the first frame as a PNG.
pub(crate) fn convert_to_png(bytes: &[u8], limits: ImageDecodeLimits) -> Result<Vec<u8>> {
    let frame = Frame::open(bytes, limits)?;
    // SAFETY: `frame` shows that COM runs on this thread. The output stream outlives the
    // encoder, and null vendor pointers allow WIC codec selection.
    unsafe {
        let output = SHCreateMemStream(None).context("creating PNG output stream")?;
        let encoder = frame
            .factory
            .CreateEncoder(&GUID_ContainerFormatPng, ptr::null())?;
        encoder.Initialize(&output, WICBitmapEncoderNoCache)?;
        let mut destination = None;
        encoder.CreateNewFrame(&mut destination, ptr::null_mut())?;
        let destination = destination.context("missing WIC encoder frame")?;
        destination.Initialize(None)?;
        destination.SetSize(frame.canvas_width, frame.canvas_height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        destination.SetPixelFormat(&mut format)?;
        ensure!(
            format == GUID_WICPixelFormat32bppBGRA,
            "PNG encoder rejected BGRA"
        );

        if (frame.width, frame.height) == (frame.canvas_width, frame.canvas_height) {
            destination.WriteSource(&frame.source, ptr::null())?;
        } else {
            let mut canvas = vec![0; frame.canvas_len()];
            frame.copy_pixels(&mut canvas)?;
            destination.WritePixels(frame.canvas_height, frame.stride() as u32, &canvas)?;
        }
        destination.Commit()?;
        encoder.Commit()?;

        let len = IStream_Size(&output)?;
        ensure!(
            len > 0 && len <= limits.max_image_bytes,
            "invalid clipboard PNG length"
        );
        let len = u32::try_from(len)?;
        IStream_Reset(&output)?;
        let mut png = vec![0; len as usize];
        // SAFETY: IStream_Read writes exactly `len` bytes or fails, and does
        // not retain the pointer to the writable vector.
        IStream_Read(&output, png.as_mut_ptr().cast(), len)?;
        Ok(png)
    }
}

/// Decodes the first frame into the contents of `CF_DIBV5`.
pub(crate) fn convert_to_dib(bytes: &[u8], limits: ImageDecodeLimits) -> Result<Vec<u8>> {
    const HEADER_LEN: usize = size_of::<BITMAPV5HEADER>();

    let frame = Frame::open(bytes, limits)?;
    let header = BITMAPV5HEADER {
        bV5Size: HEADER_LEN as u32,
        bV5Width: frame.canvas_width as i32,
        bV5Height: frame.canvas_height as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: frame.canvas_len() as u32,
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: u32::from_be_bytes(*b"sRGB"),
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    let mut dib = vec![0; HEADER_LEN + frame.canvas_len()];
    // SAFETY: The vector starts with room for the header, which has no padding.
    unsafe {
        dib.as_mut_ptr()
            .cast::<BITMAPV5HEADER>()
            .write_unaligned(header)
    };

    let pixels = &mut dib[HEADER_LEN..];
    frame.copy_pixels(pixels)?;
    // The bottom row of a bitmap comes first.
    let stride = frame.stride();
    let (top, bottom) = pixels.split_at_mut(frame.canvas_height as usize / 2 * stride);
    for (upper, lower) in top
        .chunks_exact_mut(stride)
        .zip(bottom.rchunks_exact_mut(stride))
    {
        upper.swap_with_slice(lower);
    }
    Ok(dib)
}

/// # Safety
/// `name` must point to a null-terminated UTF-16 metadata query for the call.
unsafe fn gif_field(reader: &IWICMetadataQueryReader, name: PCWSTR) -> Result<u32> {
    let mut value = PROPVARIANT::default();
    // SAFETY: The caller supplies a static, null-terminated WIC query. The
    // initialized output is cleared by PROPVARIANT's destructor.
    unsafe { reader.GetMetadataByName(name, &mut value)? };
    Ok(u32::try_from(&value)?)
}
