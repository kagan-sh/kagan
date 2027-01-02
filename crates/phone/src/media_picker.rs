use kg_domain::Attachment;

pub const MEDIA_UNAVAILABLE_MESSAGE: &str =
    "Photo library is only available on iOS devices and simulators.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaPickResult {
    Picked(Attachment),
    Cancelled,
    Unavailable(String),
}

pub fn present_photo_picker(on_result: impl FnOnce(MediaPickResult) + Send + 'static) {
    #[cfg(target_os = "ios")]
    {
        ios::present(Box::new(on_result));
    }
    #[cfg(not(target_os = "ios"))]
    {
        on_result(MediaPickResult::Unavailable(
            MEDIA_UNAVAILABLE_MESSAGE.to_owned(),
        ));
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::ptr;

    use block2::RcBlock;
    use kg_domain::{Attachment, base64};
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{DefinedClass as _, MainThreadOnly, class, define_class, msg_send};
    use objc2_foundation::{MainThreadMarker, NSObject, NSString};

    use super::{MEDIA_UNAVAILABLE_MESSAGE, MediaPickResult};
    use crate::scanner::{CgPoint, CgRect, CgSize, top_view_controller};

    type Callback = Box<dyn FnOnce(MediaPickResult) + Send + 'static>;

    const MAX_DIMENSION: f64 = 1600.0;
    const JPEG_QUALITY: f64 = 0.82;

    #[repr(C)]
    struct DispatchObject {
        _private: [u8; 0],
    }

    #[link(name = "PhotosUI", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {
        fn UIImageJPEGRepresentation(image: *mut AnyObject, quality: f64) -> *mut AnyObject;
        fn UIImagePNGRepresentation(image: *mut AnyObject) -> *mut AnyObject;
        fn UIGraphicsBeginImageContextWithOptions(size: CgSize, opaque: Bool, scale: f64);
        fn UIGraphicsGetImageFromCurrentImageContext() -> *mut AnyObject;
        fn UIGraphicsEndImageContext();
    }

    unsafe extern "C" {
        static _dispatch_main_q: DispatchObject;
        fn dispatch_async_f(
            queue: *const DispatchObject,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    thread_local! {
        static ACTIVE_DELEGATE: RefCell<Option<Retained<PhotoPickerDelegate>>> =
            const { RefCell::new(None) };
    }

    struct DelegateIvars {
        callback: RefCell<Option<Callback>>,
        finished: Cell<bool>,
    }

    define_class!(
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[name = "KaganPhotoPickerDelegate"]
        #[ivars = DelegateIvars]
        struct PhotoPickerDelegate;

        impl PhotoPickerDelegate {
            #[unsafe(method(picker:didFinishPicking:))]
            fn did_finish_picking(&self, picker: *mut AnyObject, results: *mut AnyObject) {
                // SAFETY: Dismissing PHPickerViewController on the main thread.
                unsafe {
                    if !picker.is_null() {
                        let _: () = msg_send![
                            picker,
                            dismissViewControllerAnimated: Bool::YES,
                            completion: ptr::null::<AnyObject>()
                        ];
                    }
                }
                if self.ivars().finished.replace(true) {
                    return;
                }
                let Some(callback) = self.ivars().callback.borrow_mut().take() else {
                    clear_delegate();
                    return;
                };
                handle_picker_results(results, callback);
                clear_delegate();
            }
        }
    );

    impl PhotoPickerDelegate {
        fn new(mtm: MainThreadMarker, callback: Callback) -> Retained<Self> {
            let alloc: Allocated<Self> = mtm.alloc();
            let this = alloc.set_ivars(DelegateIvars {
                callback: RefCell::new(Some(callback)),
                finished: Cell::new(false),
            });
            // SAFETY: Initializing NSObject subclass on main thread.
            unsafe { msg_send![super(this), init] }
        }
    }

    fn clear_delegate() {
        ACTIVE_DELEGATE.with(|slot| {
            let _ = slot.borrow_mut().take();
        });
    }

    pub(super) fn present(callback: Callback) {
        let Some(mtm) = MainThreadMarker::new() else {
            callback(MediaPickResult::Unavailable(
                MEDIA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        };
        let Some(presenter) = top_view_controller() else {
            callback(MediaPickResult::Unavailable(
                MEDIA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        };
        let delegate = PhotoPickerDelegate::new(mtm, callback);
        ACTIVE_DELEGATE.with(|slot| {
            *slot.borrow_mut() = Some(delegate.clone());
        });
        // SAFETY: Constructing and presenting PHPickerViewController on the main thread.
        unsafe {
            let config: Option<Retained<AnyObject>> = msg_send![class!(PHPickerConfiguration), new];
            let Some(config) = config else {
                clear_delegate();
                return;
            };
            let filter: *mut AnyObject = msg_send![class!(PHPickerFilter), imagesFilter];
            if !filter.is_null() {
                let _: () = msg_send![&*config, setFilter: filter];
            }
            let _: () = msg_send![&*config, setSelectionLimit: 1_isize];
            let alloc: Allocated<AnyObject> = msg_send![class!(PHPickerViewController), alloc];
            let picker: Option<Retained<AnyObject>> =
                msg_send![alloc, initWithConfiguration: &*config];
            let Some(picker) = picker else {
                clear_delegate();
                return;
            };
            let _: () = msg_send![&*picker, setDelegate: &*delegate];
            let _: () = msg_send![
                presenter,
                presentViewController: &*picker,
                animated: Bool::YES,
                completion: ptr::null::<AnyObject>()
            ];
        }
    }

    fn handle_picker_results(results: *mut AnyObject, callback: Callback) {
        if results.is_null() {
            callback(MediaPickResult::Cancelled);
            return;
        }
        // SAFETY: Inspecting NSArray<PHPickerResult *> and requesting UIImage via NSItemProvider.
        unsafe {
            let count: usize = msg_send![results, count];
            if count == 0 {
                callback(MediaPickResult::Cancelled);
                return;
            }
            let first: *mut AnyObject = msg_send![results, objectAtIndex: 0_usize];
            if first.is_null() {
                callback(MediaPickResult::Cancelled);
                return;
            }
            let provider: *mut AnyObject = msg_send![first, itemProvider];
            if provider.is_null() {
                callback(MediaPickResult::Cancelled);
                return;
            }
            let suggested: Option<Retained<NSString>> = msg_send![provider, suggestedName];
            let base_name = suggested
                .map(|s| s.to_string())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "photo".to_owned());
            let ui_image_cls = class!(UIImage);
            let can_load: Bool = msg_send![provider, canLoadObjectOfClass: ui_image_cls];
            if !can_load.as_bool() {
                callback(MediaPickResult::Unavailable(
                    "Selected item could not be loaded as an image.".to_owned(),
                ));
                return;
            }
            let slot = RefCell::new(Some((callback, base_name)));
            let block = RcBlock::new(move |object: *mut AnyObject, _error: *mut AnyObject| {
                let Some((cb, name)) = slot.borrow_mut().take() else {
                    return;
                };
                let result = encode_ui_image(object, &name);
                let payload = Box::new((result, cb));
                let ctx = Box::into_raw(payload).cast::<c_void>();
                // SAFETY: Dispatching photo result back onto the main queue.
                dispatch_async_f(&raw const _dispatch_main_q, ctx, deliver_result);
            });
            let _: *mut AnyObject = msg_send![
                provider,
                loadObjectOfClass: ui_image_cls,
                completionHandler: &*block
            ];
        }
    }

    extern "C" fn deliver_result(context: *mut c_void) {
        // SAFETY: Context was allocated with Box::into_raw in handle_picker_results.
        let (result, callback) =
            *unsafe { Box::from_raw(context.cast::<(MediaPickResult, Callback)>()) };
        callback(result);
    }

    fn encode_ui_image(image: *mut AnyObject, base_name: &str) -> MediaPickResult {
        if image.is_null() {
            return MediaPickResult::Unavailable("Could not decode selected photo.".to_owned());
        }
        // SAFETY: Querying UIImage size, downscaling if needed, and encoding to JPEG/PNG bytes.
        unsafe {
            let size: CgSize = msg_send![image, size];
            let max_edge = size.width.max(size.height);
            let target_image = if max_edge > MAX_DIMENSION && size.width > 0.0 && size.height > 0.0
            {
                let ratio = MAX_DIMENSION / max_edge;
                let next_size = CgSize {
                    width: (size.width * ratio).round().max(1.0),
                    height: (size.height * ratio).round().max(1.0),
                };
                UIGraphicsBeginImageContextWithOptions(next_size, Bool::NO, 1.0);
                let rect = CgRect {
                    origin: CgPoint { x: 0.0, y: 0.0 },
                    size: next_size,
                };
                let _: () = msg_send![image, drawInRect: rect];
                let resized = UIGraphicsGetImageFromCurrentImageContext();
                UIGraphicsEndImageContext();
                if resized.is_null() { image } else { resized }
            } else {
                image
            };
            let jpeg = UIImageJPEGRepresentation(target_image, JPEG_QUALITY);
            let (ns_data, mime_type, ext) = if jpeg.is_null() {
                let png = UIImagePNGRepresentation(target_image);
                if png.is_null() {
                    return MediaPickResult::Unavailable(
                        "Failed to encode selected photo.".to_owned(),
                    );
                }
                (png, "image/png", "png")
            } else {
                (jpeg, "image/jpeg", "jpg")
            };
            let length: usize = msg_send![ns_data, length];
            let ptr: *const u8 = msg_send![ns_data, bytes];
            if ptr.is_null() || length == 0 {
                return MediaPickResult::Unavailable("Selected photo was empty.".to_owned());
            }
            let bytes = std::slice::from_raw_parts(ptr, length);
            let encoded = base64::encode(bytes);
            let file_name = if base_name.contains('.') {
                base_name.to_owned()
            } else {
                format!("{base_name}.{ext}")
            };
            MediaPickResult::Picked(Attachment::Image {
                name: file_name,
                mime_type: mime_type.to_owned(),
                data: encoded,
                uri: None,
                size: length as u64,
            })
        }
    }
}
