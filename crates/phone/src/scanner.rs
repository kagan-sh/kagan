pub const CAMERA_UNAVAILABLE_MESSAGE: &str =
    "Camera unavailable — paste your pairing link or scan with the iOS Camera app.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QrScanResult {
    Scanned(String),
    Cancelled,
    Unavailable(String),
}

pub fn present_qr_scanner(on_result: impl FnOnce(QrScanResult) + Send + 'static) {
    #[cfg(target_os = "ios")]
    {
        ios::present(Box::new(on_result));
    }
    #[cfg(not(target_os = "ios"))]
    {
        on_result(QrScanResult::Unavailable(
            CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
        ));
    }
}

#[cfg(target_os = "ios")]
pub(crate) use ios::{CgPoint, CgRect, CgSize};

#[cfg(target_os = "ios")]
pub(crate) fn top_view_controller() -> Option<*mut objc2::runtime::AnyObject> {
    ios::top_view_controller()
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};

    use block2::RcBlock;
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{
        DefinedClass as _, MainThreadOnly, class, define_class, extern_class, msg_send, sel,
    };
    use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSString};

    use super::{CAMERA_UNAVAILABLE_MESSAGE, QrScanResult};

    type Callback = Box<dyn FnOnce(QrScanResult) + Send + 'static>;

    #[repr(C)]
    struct DispatchObject {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct CgPoint {
        pub(crate) x: f64,
        pub(crate) y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct CgSize {
        pub(crate) width: f64,
        pub(crate) height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct CgRect {
        pub(crate) origin: CgPoint,
        pub(crate) size: CgSize,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct UiEdgeInsets {
        top: f64,
        left: f64,
        bottom: f64,
        right: f64,
    }

    // SAFETY: Field layout matches CoreGraphics CGPoint on 64-bit Apple targets.
    unsafe impl Encode for CgPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    // SAFETY: CgPoint is a plain C struct with valid Encode implementation.
    unsafe impl RefEncode for CgPoint {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    // SAFETY: Field layout matches CoreGraphics CGSize on 64-bit Apple targets.
    unsafe impl Encode for CgSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    // SAFETY: CgSize is a plain C struct with valid Encode implementation.
    unsafe impl RefEncode for CgSize {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    // SAFETY: Field layout matches CoreGraphics CGRect on 64-bit Apple targets.
    unsafe impl Encode for CgRect {
        const ENCODING: Encoding =
            Encoding::Struct("CGRect", &[CgPoint::ENCODING, CgSize::ENCODING]);
    }
    // SAFETY: CgRect is a plain C struct with valid Encode implementation.
    unsafe impl RefEncode for CgRect {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    // SAFETY: Field layout matches UIKit UIEdgeInsets on 64-bit Apple targets.
    unsafe impl Encode for UiEdgeInsets {
        const ENCODING: Encoding = Encoding::Struct(
            "UIEdgeInsets",
            &[f64::ENCODING, f64::ENCODING, f64::ENCODING, f64::ENCODING],
        );
    }
    // SAFETY: UiEdgeInsets is a plain C struct with valid Encode implementation.
    unsafe impl RefEncode for UiEdgeInsets {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeVideo: *const AnyObject;
        static AVMetadataObjectTypeQRCode: *const AnyObject;
        static AVLayerVideoGravityResizeAspectFill: *const AnyObject;
    }

    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {}

    unsafe extern "C" {
        static _dispatch_main_q: DispatchObject;
        fn dispatch_async_f(
            queue: *const DispatchObject,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    extern_class!(
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[name = "UIViewController"]
        struct UiViewController;
    );

    struct ScannerIvars {
        callback: RefCell<Option<Callback>>,
        finished: Cell<bool>,
        session: RefCell<Option<Retained<AnyObject>>>,
        preview_layer: RefCell<Option<Retained<AnyObject>>>,
        viewfinder: RefCell<Option<Retained<AnyObject>>>,
        hint_label: RefCell<Option<Retained<AnyObject>>>,
        cancel_button: RefCell<Option<Retained<AnyObject>>>,
    }

    define_class!(
        #[unsafe(super = UiViewController)]
        #[thread_kind = MainThreadOnly]
        #[name = "KaganQrScannerViewController"]
        #[ivars = ScannerIvars]
        struct QrScannerViewController;

        impl QrScannerViewController {
            #[unsafe(method(viewDidLoad))]
            fn view_did_load(&self) {
                // SAFETY: Calling super's viewDidLoad on UIViewController on the main thread.
                unsafe {
                    let _: () = msg_send![super(self), viewDidLoad];
                }
                self.setup_scanner_ui();
            }

            #[unsafe(method(viewDidLayoutSubviews))]
            fn view_did_layout_subviews(&self) {
                // SAFETY: Calling super's viewDidLayoutSubviews on UIViewController on main thread.
                unsafe {
                    let _: () = msg_send![super(self), viewDidLayoutSubviews];
                }
                self.layout_scanner_ui();
            }

            #[unsafe(method(viewDidAppear:))]
            fn view_did_appear(&self, animated: Bool) {
                // SAFETY: Calling super's viewDidAppear: on UIViewController on main thread.
                unsafe {
                    let _: () = msg_send![super(self), viewDidAppear: animated];
                }
                if let Some(session) = self.ivars().session.borrow().as_ref() {
                    // SAFETY: session is a valid AVCaptureSession; startRunning is valid on iOS.
                    unsafe {
                        let _: () = msg_send![session, startRunning];
                    }
                }
            }

            #[unsafe(method(viewDidDisappear:))]
            fn view_did_disappear(&self, animated: Bool) {
                // SAFETY: Calling super's viewDidDisappear: on UIViewController on main thread.
                unsafe {
                    let _: () = msg_send![super(self), viewDidDisappear: animated];
                }
                self.stop_session();
                // SAFETY: isBeingDismissed is a standard UIViewController BOOL getter.
                let dismissed: Bool = unsafe { msg_send![self, isBeingDismissed] };
                if dismissed.as_bool() {
                    self.finish(QrScanResult::Cancelled);
                }
            }

            #[unsafe(method(cancelTapped:))]
            fn cancel_tapped(&self, _sender: *mut AnyObject) {
                self.stop_session();
                self.dismiss_self();
                self.finish(QrScanResult::Cancelled);
            }

            #[unsafe(method(captureOutput:didOutputMetadataObjects:fromConnection:))]
            fn did_output_metadata(
                &self,
                _output: *mut AnyObject,
                metadata_objects: *mut AnyObject,
                _connection: *mut AnyObject,
            ) {
                if self.ivars().finished.get() || metadata_objects.is_null() {
                    return;
                }
                let Some(code) = extract_qr_string(metadata_objects) else {
                    return;
                };
                self.stop_session();
                trigger_success_haptic();
                self.dismiss_self();
                self.finish(QrScanResult::Scanned(code));
            }
        }
    );

    impl QrScannerViewController {
        fn new(mtm: MainThreadMarker, callback: Callback) -> Retained<Self> {
            let alloc: Allocated<Self> = mtm.alloc();
            let this = alloc.set_ivars(ScannerIvars {
                callback: RefCell::new(Some(callback)),
                finished: Cell::new(false),
                session: RefCell::new(None),
                preview_layer: RefCell::new(None),
                viewfinder: RefCell::new(None),
                hint_label: RefCell::new(None),
                cancel_button: RefCell::new(None),
            });
            // SAFETY: Initializing UIViewController subclass with initWithNibName:bundle: nil.
            unsafe {
                msg_send![super(this), initWithNibName: ptr::null::<AnyObject>(), bundle: ptr::null::<AnyObject>()]
            }
        }

        fn finish(&self, result: QrScanResult) {
            if self.ivars().finished.replace(true) {
                return;
            }
            if let Some(callback) = self.ivars().callback.borrow_mut().take() {
                callback(result);
            }
        }

        fn stop_session(&self) {
            if let Some(session) = self.ivars().session.borrow().as_ref() {
                // SAFETY: session is a valid AVCaptureSession; stopRunning is safe to call repeatedly.
                unsafe {
                    let running: Bool = msg_send![session, isRunning];
                    if running.as_bool() {
                        let _: () = msg_send![session, stopRunning];
                    }
                }
            }
        }

        fn dismiss_self(&self) {
            // SAFETY: Dismissing self modally on the main thread.
            unsafe {
                let _: () = msg_send![
                    self,
                    dismissViewControllerAnimated: Bool::YES,
                    completion: ptr::null::<AnyObject>()
                ];
            }
        }

        fn setup_scanner_ui(&self) {
            // SAFETY: Main-thread UIKit and AVFoundation setup for QR capture.
            unsafe {
                let view: *mut AnyObject = msg_send![self, view];
                if view.is_null() {
                    self.finish(QrScanResult::Unavailable(
                        CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
                    ));
                    return;
                }
                let black: *mut AnyObject = msg_send![class!(UIColor), blackColor];
                let _: () = msg_send![view, setBackgroundColor: black];

                let Some(session) = self.build_capture_session() else {
                    self.dismiss_self();
                    self.finish(QrScanResult::Unavailable(
                        CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
                    ));
                    return;
                };

                let preview_layer: Option<Retained<AnyObject>> =
                    msg_send![class!(AVCaptureVideoPreviewLayer), layerWithSession: &*session];
                if let Some(layer) = preview_layer {
                    let _: () =
                        msg_send![&*layer, setVideoGravity: AVLayerVideoGravityResizeAspectFill];
                    let root_layer: *mut AnyObject = msg_send![view, layer];
                    let _: () = msg_send![root_layer, addSublayer: &*layer];
                    *self.ivars().preview_layer.borrow_mut() = Some(layer);
                }
                *self.ivars().session.borrow_mut() = Some(session);

                self.attach_overlay_views(view);
            }
        }

        fn build_capture_session(&self) -> Option<Retained<AnyObject>> {
            // SAFETY: Constructing AVCaptureSession, input, and QR metadata output on main thread.
            unsafe {
                let device: *mut AnyObject = msg_send![class!(AVCaptureDevice), defaultDeviceWithMediaType: AVMediaTypeVideo];
                if device.is_null() {
                    return None;
                }
                let mut error: *mut AnyObject = ptr::null_mut();
                let input: *mut AnyObject = msg_send![
                    class!(AVCaptureDeviceInput),
                    deviceInputWithDevice: device,
                    error: &mut error
                ];
                if input.is_null() {
                    return None;
                }
                let session: Option<Retained<AnyObject>> = msg_send![class!(AVCaptureSession), new];
                let session = session?;
                let can_add_input: Bool = msg_send![&*session, canAddInput: input];
                if !can_add_input.as_bool() {
                    return None;
                }
                let _: () = msg_send![&*session, addInput: input];

                let output: Option<Retained<AnyObject>> =
                    msg_send![class!(AVCaptureMetadataOutput), new];
                let output = output?;
                let can_add_output: Bool = msg_send![&*session, canAddOutput: &*output];
                if !can_add_output.as_bool() {
                    return None;
                }
                let _: () = msg_send![&*session, addOutput: &*output];

                let main_queue = (&raw const _dispatch_main_q).cast::<AnyObject>();
                let _: () = msg_send![
                    &*output,
                    setMetadataObjectsDelegate: self,
                    queue: main_queue
                ];
                let qr_type = NonNull::new(AVMetadataObjectTypeQRCode.cast_mut())?;
                let types = NSArray::from_slice(&[qr_type.as_ref()]);
                let _: () = msg_send![&*output, setMetadataObjectTypes: &*types];
                Some(session)
            }
        }

        fn attach_overlay_views(&self, root_view: *mut AnyObject) {
            // SAFETY: Creating standard UIView/UILabel/UIButton subviews on the main thread.
            unsafe {
                let clear: *mut AnyObject = msg_send![class!(UIColor), clearColor];
                let white: *mut AnyObject = msg_send![class!(UIColor), whiteColor];
                let border_ui: *mut AnyObject =
                    msg_send![class!(UIColor), colorWithWhite: 1.0_f64, alpha: 0.85_f64];
                let border_cg: *const c_void = msg_send![border_ui, CGColor];

                let viewfinder: Option<Retained<AnyObject>> = msg_send![class!(UIView), new];
                if let Some(vf) = viewfinder {
                    let _: () = msg_send![&*vf, setBackgroundColor: clear];
                    let _: () = msg_send![&*vf, setUserInteractionEnabled: Bool::NO];
                    let layer: *mut AnyObject = msg_send![&*vf, layer];
                    let _: () = msg_send![layer, setCornerRadius: 18.0_f64];
                    let _: () = msg_send![layer, setBorderWidth: 2.0_f64];
                    let _: () = msg_send![layer, setBorderColor: border_cg];
                    let _: () = msg_send![root_view, addSubview: &*vf];
                    *self.ivars().viewfinder.borrow_mut() = Some(vf);
                }

                let hint: Option<Retained<AnyObject>> = msg_send![class!(UILabel), new];
                if let Some(label) = hint {
                    let text = NSString::from_str("Point at Kagan QR code");
                    let font: *mut AnyObject =
                        msg_send![class!(UIFont), systemFontOfSize: 15.0_f64, weight: 0.23_f64];
                    let _: () = msg_send![&*label, setText: &*text];
                    let _: () = msg_send![&*label, setTextColor: white];
                    let _: () = msg_send![&*label, setTextAlignment: 1_isize];
                    let _: () = msg_send![&*label, setFont: font];
                    let _: () = msg_send![root_view, addSubview: &*label];
                    *self.ivars().hint_label.borrow_mut() = Some(label);
                }

                let cancel: Option<Retained<AnyObject>> =
                    msg_send![class!(UIButton), buttonWithType: 1_isize];
                if let Some(button) = cancel {
                    let title = NSString::from_str("Cancel");
                    let pill_bg: *mut AnyObject =
                        msg_send![class!(UIColor), colorWithWhite: 0.0_f64, alpha: 0.6_f64];
                    let _: () = msg_send![&*button, setTitle: &*title, forState: 0_usize];
                    let _: () = msg_send![&*button, setTitleColor: white, forState: 0_usize];
                    let _: () = msg_send![&*button, setBackgroundColor: pill_bg];
                    let layer: *mut AnyObject = msg_send![&*button, layer];
                    let _: () = msg_send![layer, setCornerRadius: 22.0_f64];
                    let _: () = msg_send![
                        &*button,
                        addTarget: self,
                        action: sel!(cancelTapped:),
                        forControlEvents: 64_usize
                    ];
                    let _: () = msg_send![root_view, addSubview: &*button];
                    *self.ivars().cancel_button.borrow_mut() = Some(button);
                }
            }
        }

        fn layout_scanner_ui(&self) {
            // SAFETY: Querying view bounds/safeAreaInsets and updating subview frames on main thread.
            unsafe {
                let view: *mut AnyObject = msg_send![self, view];
                if view.is_null() {
                    return;
                }
                let bounds: CgRect = msg_send![view, bounds];
                let insets: UiEdgeInsets = msg_send![view, safeAreaInsets];

                if let Some(layer) = self.ivars().preview_layer.borrow().as_ref() {
                    let _: () = msg_send![&**layer, setFrame: bounds];
                }

                let box_size = (bounds.size.width * 0.65).clamp(180.0, 260.0);
                let vf_x = (bounds.size.width - box_size) * 0.5;
                let vf_y = (bounds.size.height - box_size) * 0.5 - 24.0;
                if let Some(vf) = self.ivars().viewfinder.borrow().as_ref() {
                    let frame = CgRect {
                        origin: CgPoint { x: vf_x, y: vf_y },
                        size: CgSize {
                            width: box_size,
                            height: box_size,
                        },
                    };
                    let _: () = msg_send![&**vf, setFrame: frame];
                }

                if let Some(label) = self.ivars().hint_label.borrow().as_ref() {
                    let frame = CgRect {
                        origin: CgPoint {
                            x: 24.0,
                            y: vf_y + box_size + 20.0,
                        },
                        size: CgSize {
                            width: (bounds.size.width - 48.0).max(0.0),
                            height: 24.0,
                        },
                    };
                    let _: () = msg_send![&**label, setFrame: frame];
                }

                if let Some(button) = self.ivars().cancel_button.borrow().as_ref() {
                    let btn_w = 88.0;
                    let btn_h = 44.0;
                    let frame = CgRect {
                        origin: CgPoint {
                            x: bounds.size.width - btn_w - 16.0 - insets.right,
                            y: insets.top + 12.0,
                        },
                        size: CgSize {
                            width: btn_w,
                            height: btn_h,
                        },
                    };
                    let _: () = msg_send![&**button, setFrame: frame];
                }
            }
        }
    }

    pub(super) fn present(callback: Callback) {
        let Some(mtm) = MainThreadMarker::new() else {
            callback(QrScanResult::Unavailable(
                CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        };

        // SAFETY: Querying AVCaptureDevice availability and authorization status on iOS.
        let (has_camera, auth_status) = unsafe {
            let device: *mut AnyObject =
                msg_send![class!(AVCaptureDevice), defaultDeviceWithMediaType: AVMediaTypeVideo];
            let status: isize = msg_send![
                class!(AVCaptureDevice),
                authorizationStatusForMediaType: AVMediaTypeVideo
            ];
            (!device.is_null(), status)
        };

        if !has_camera {
            callback(QrScanResult::Unavailable(
                CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        }

        match auth_status {
            3 => present_controller(mtm, callback),
            0 => request_camera_permission(callback),
            _ => callback(QrScanResult::Unavailable(
                CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
            )),
        }
    }

    fn request_camera_permission(callback: Callback) {
        let slot = RefCell::new(Some(callback));
        let block = RcBlock::new(move |granted: Bool| {
            let Some(cb) = slot.borrow_mut().take() else {
                return;
            };
            let payload = Box::new((granted.as_bool(), cb));
            let ctx = Box::into_raw(payload).cast::<c_void>();
            // SAFETY: Dispatching completion back onto the UIKit main queue.
            unsafe {
                dispatch_async_f(&raw const _dispatch_main_q, ctx, finish_permission_request);
            }
        });
        // SAFETY: Requesting camera access via AVFoundation on iOS.
        unsafe {
            let _: () = msg_send![
                class!(AVCaptureDevice),
                requestAccessForMediaType: AVMediaTypeVideo,
                completionHandler: &*block
            ];
        }
    }

    extern "C" fn finish_permission_request(context: *mut c_void) {
        // SAFETY: Context was allocated with Box::into_raw in request_camera_permission.
        let (granted, callback) = *unsafe { Box::from_raw(context.cast::<(bool, Callback)>()) };
        if !granted {
            callback(QrScanResult::Unavailable(
                CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            callback(QrScanResult::Unavailable(
                CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        };
        present_controller(mtm, callback);
    }

    fn present_controller(mtm: MainThreadMarker, callback: Callback) {
        let Some(presenter) = top_view_controller() else {
            callback(QrScanResult::Unavailable(
                CAMERA_UNAVAILABLE_MESSAGE.to_owned(),
            ));
            return;
        };
        let controller = QrScannerViewController::new(mtm, callback);
        // SAFETY: Presenting modal UIViewController from the active key window's top VC on main thread.
        unsafe {
            let _: () = msg_send![
                presenter,
                presentViewController: &*controller,
                animated: Bool::YES,
                completion: ptr::null::<AnyObject>()
            ];
        }
    }

    pub(super) fn top_view_controller() -> Option<*mut AnyObject> {
        // SAFETY: Traversing UIApplication scenes and windows on the main thread.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
            if app.is_null() {
                return None;
            }
            let scenes: *mut AnyObject = msg_send![app, connectedScenes];
            let all_scenes: *mut AnyObject = msg_send![scenes, allObjects];
            let scene_count: usize = msg_send![all_scenes, count];
            let window_scene_cls = class!(UIWindowScene);
            let mut root_vc: *mut AnyObject = ptr::null_mut();
            for index in 0..scene_count {
                let scene: *mut AnyObject = msg_send![all_scenes, objectAtIndex: index];
                let is_window_scene: Bool = msg_send![scene, isKindOfClass: window_scene_cls];
                if !is_window_scene.as_bool() {
                    continue;
                }
                let windows: *mut AnyObject = msg_send![scene, windows];
                let win_count: usize = msg_send![windows, count];
                for win_index in 0..win_count {
                    let window: *mut AnyObject = msg_send![windows, objectAtIndex: win_index];
                    let is_key: Bool = msg_send![window, isKeyWindow];
                    let candidate: *mut AnyObject = msg_send![window, rootViewController];
                    if !candidate.is_null() {
                        root_vc = candidate;
                        if is_key.as_bool() {
                            break;
                        }
                    }
                }
                if !root_vc.is_null() {
                    break;
                }
            }
            if root_vc.is_null() {
                return None;
            }
            let mut top = root_vc;
            loop {
                let presented: *mut AnyObject = msg_send![top, presentedViewController];
                if presented.is_null() {
                    break;
                }
                top = presented;
            }
            Some(top)
        }
    }

    fn extract_qr_string(metadata_objects: *mut AnyObject) -> Option<String> {
        // SAFETY: Iterating NSArray of AVMetadataMachineReadableCodeObject from AVFoundation callback.
        unsafe {
            let count: usize = msg_send![metadata_objects, count];
            for index in 0..count {
                let item: *mut AnyObject = msg_send![metadata_objects, objectAtIndex: index];
                if item.is_null() {
                    continue;
                }
                let responds: Bool = msg_send![item, respondsToSelector: sel!(stringValue)];
                if !responds.as_bool() {
                    continue;
                }
                let value: *mut NSString = msg_send![item, stringValue];
                if let Some(ns_str) = value.as_ref() {
                    let text = ns_str.to_string();
                    if !text.trim().is_empty() {
                        return Some(text);
                    }
                }
            }
            None
        }
    }

    fn trigger_success_haptic() {
        // SAFETY: Invoking UINotificationFeedbackGenerator on the main thread.
        unsafe {
            let generator: Option<Retained<AnyObject>> =
                msg_send![class!(UINotificationFeedbackGenerator), new];
            if let Some(generator) = generator {
                let _: () = msg_send![&*generator, notificationOccurred: 0_isize];
            }
        }
    }
}
