use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSBitmapImageRepPropertyKey, NSImage,
    NSWindowOcclusionState,
};
use objc2_foundation::{NSDictionary, NSError};
use objc2_web_kit::WKSnapshotConfiguration;

use crate::CaptureError;
use crate::capture::SnapshotSender;

use super::webview::RawWebView;

impl RawWebView {
    pub(super) fn snapshot(&self, sender: SnapshotSender) -> Result<(), CaptureError> {
        let mtm = MainThreadMarker::new().ok_or(CaptureError::NotMainThread)?;
        let webview = self.page_for_clicks();
        let presented = self.webview.window().is_some_and(|window| {
            window.isVisible()
                && window
                    .occlusionState()
                    .contains(NSWindowOcclusionState::Visible)
        });
        // SAFETY: the configuration is created on the main thread and the webview and block are live for the call.
        unsafe {
            let configuration = WKSnapshotConfiguration::new(mtm);
            // An offscreen window gets no screen updates, so wait for them only on a presented window.
            configuration.setAfterScreenUpdates(presented);
            let handler = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
                let pixels = snapshot_bytes(image, error)
                    .and_then(|bytes| crate::capture::decode_png(&bytes));
                let _ = sender.try_send(pixels);
            });
            webview.takeSnapshotWithConfiguration_completionHandler(Some(&configuration), &handler);
        }
        Ok(())
    }
}

fn snapshot_bytes(image: *mut NSImage, error: *mut NSError) -> Result<Vec<u8>, CaptureError> {
    // SAFETY: WebKit passes live NSImage and NSError pointers to the completion handler on the main thread.
    unsafe {
        if !error.is_null() {
            return Err(CaptureError::Failed(
                (&*error).localizedDescription().to_string(),
            ));
        }
        if image.is_null() {
            return Err(CaptureError::Unavailable);
        }
        let tiff = (&*image)
            .TIFFRepresentation()
            .ok_or(CaptureError::Unavailable)?;
        let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or(CaptureError::Unavailable)?;
        let properties: Retained<NSDictionary<NSBitmapImageRepPropertyKey, AnyObject>> =
            NSDictionary::new();
        let data = rep
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
            .ok_or(CaptureError::Unavailable)?;
        Ok(data.to_vec())
    }
}
