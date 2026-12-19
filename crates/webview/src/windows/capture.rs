use webview2_com::CapturePreviewCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
use windows::Win32::Foundation::{E_UNEXPECTED, HGLOBAL};
use windows::Win32::System::Com::{
    IStream, STREAM_SEEK_SET, StructuredStorage::CreateStreamOnHGlobal,
};

use crate::CaptureError;
use crate::capture::SnapshotSender;

use super::webview::RawWebView;

impl RawWebView {
    pub(super) fn snapshot(&self, sender: SnapshotSender) -> Result<(), CaptureError> {
        // SAFETY: COM is initialized on this UI thread; the stream and handler stay live for the call.
        unsafe {
            let stream = CreateStreamOnHGlobal(HGLOBAL(std::ptr::null_mut()), true)
                .map_err(|error| CaptureError::Failed(error.to_string()))?;
            let captured = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |code| {
                let result = code
                    .and_then(|()| stream_bytes(&captured))
                    .map_err(|error| CaptureError::Failed(error.to_string()))
                    .and_then(|bytes| crate::capture::decode_png(&bytes));
                let _ = sender.try_send(result);
                Ok(())
            }));
            self.webview
                .CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
                .map_err(|error| CaptureError::Failed(error.to_string()))
        }
    }
}

fn stream_bytes(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    // SAFETY: the stream is live and read from its start into a buffer this call owns.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 8192];
        let capacity =
            u32::try_from(chunk.len()).map_err(|_| windows::core::Error::from(E_UNEXPECTED))?;
        loop {
            let mut read = 0u32;
            stream
                .Read(
                    chunk.as_mut_ptr().cast::<std::ffi::c_void>(),
                    capacity,
                    Some(&raw mut read),
                )
                .ok()?;
            if read == 0 {
                break;
            }
            let used = usize::try_from(read).unwrap_or(chunk.len());
            bytes.extend_from_slice(&chunk[..used.min(chunk.len())]);
        }
        Ok(bytes)
    }
}
