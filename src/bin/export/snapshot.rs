use std::{
    cell::RefCell,
    io, ptr,
    rc::Rc,
    time::{Duration, Instant},
};

use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class,
    rc::{Retained, autoreleasepool},
    runtime::{AnyObject, ProtocolObject},
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSApplication,
    NSApplicationActivationPolicy, NSImage,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, kCGColorSpaceSRGB,
};
use objc2_foundation::{
    NSDate, NSError, NSNumber, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRunLoop, NSSize,
    NSString,
};
use objc2_web_kit::{
    WKContentWorld, WKNavigation, WKNavigationDelegate, WKSnapshotConfiguration, WKWebView,
    WKWebViewConfiguration, WKWebpagePreferences, WKWebsiteDataStore,
};

const TIMEOUT: Duration = Duration::from_secs(30);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Option<io::Result<()>>>]
    struct MegillahExportNavigation;

    unsafe impl NSObjectProtocol for MegillahExportNavigation {}

    unsafe impl WKNavigationDelegate for MegillahExportNavigation {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.ivars().replace(Some(Ok(())));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisionally(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.ivars().replace(Some(Err(failed("loading the chapter", error))));
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.ivars().replace(Some(Err(failed("loading the chapter", error))));
        }
    }
);

pub(super) fn capture(
    document: &str,
    width: u32,
    height: u32,
    scale: u32,
    anchor: Option<&str>,
    vertical: bool,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("WebKit capture must run on the macOS main thread"))?;
    Ok(autoreleasepool(|_| {
        capture_on_main(document, width, height, scale, anchor, vertical, mtm)
    })?)
}

fn capture_on_main(
    document: &str,
    width: u32,
    height: u32,
    scale: u32,
    anchor: Option<&str>,
    vertical: bool,
    mtm: MainThreadMarker,
) -> io::Result<Vec<u8>> {
    let app = NSApplication::sharedApplication(mtm);
    // A command-line process can already be prohibited from activating. No
    // window is created even on hosts that decline to change this policy.
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);

    let frame = rect(width, height);
    // These AppKit and WebKit objects are confined to the main thread. The chapter
    // uses the shared renderer's CSP, and page-authored JavaScript is disabled.
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        if !configuration.respondsToSelector(objc2::sel!(setDefaultWebpagePreferences:)) {
            return Err(io::Error::other(
                "this macOS WebKit does not support isolated export",
            ));
        }
        configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        let preferences = WKWebpagePreferences::new(mtm);
        preferences.setAllowsContentJavaScript(false);
        configuration.setDefaultWebpagePreferences(Some(&preferences));
        let web_view =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &configuration);
        web_view.setAppearance(NSAppearance::appearanceNamed(NSAppearanceNameAqua).as_deref());
        if !web_view.respondsToSelector(
            objc2::sel!(callAsyncJavaScript:arguments:inFrame:inContentWorld:completionHandler:),
        ) {
            return Err(io::Error::other(
                "EPUB export requires macOS WebKit with async JavaScript support",
            ));
        }

        let navigation = MegillahExportNavigation::alloc(mtm).set_ivars(RefCell::new(None));
        let navigation: Retained<MegillahExportNavigation> =
            objc2::msg_send![super(navigation), init];
        web_view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*navigation)));
        web_view
            .loadHTMLString_baseURL(&NSString::from_str(document), None)
            .ok_or_else(|| io::Error::other("WebKit could not start loading the chapter"))?;
        let deadline = Instant::now() + TIMEOUT;
        let loaded = wait(navigation.ivars(), deadline, "loading the chapter");
        web_view.setNavigationDelegate(None);
        loaded?;

        let ready = layout(&web_view, anchor, vertical, mtm, deadline)?;
        if !ready {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "anchor was not found in the chapter",
            ));
        }

        let snapshot = WKSnapshotConfiguration::new(mtm);
        snapshot.setRect(frame);
        snapshot.setSnapshotWidth(Some(&NSNumber::numberWithUnsignedInt(width * scale)));
        snapshot.setAfterScreenUpdates(true);
        let result = Rc::new(RefCell::new(None));
        let completion = RcBlock::new({
            let result = Rc::clone(&result);
            move |image: *mut NSImage, error: *mut NSError| {
                let outcome = if let Some(error) = error.as_ref() {
                    Err(failed("capturing the chapter", error))
                } else {
                    Retained::retain(image)
                        .ok_or_else(|| io::Error::other("WebKit returned no snapshot"))
                };
                result.replace(Some(outcome));
            }
        });
        web_view.takeSnapshotWithConfiguration_completionHandler(Some(&snapshot), &completion);
        let image = wait(&result, deadline, "capturing the chapter")?;
        rgba(&image, width * scale, height * scale)
    }
}

fn layout(
    web_view: &WKWebView,
    anchor: Option<&str>,
    vertical: bool,
    mtm: MainThreadMarker,
    deadline: Instant,
) -> io::Result<bool> {
    // Serialize the anchor as a JavaScript literal, never as source code from the
    // chapter. Only this host script runs, in WebKit's isolated client world.
    let anchor =
        serde_json::to_string(&anchor).expect("serializing an optional string is infallible");
    let script = NSString::from_str(&format!(
        "const anchor = {anchor}; const vertical = {vertical};\n{PREPARE_VIEW}"
    ));
    let result = Rc::new(RefCell::new(None));
    let completion = RcBlock::new({
        let result = Rc::clone(&result);
        move |value: *mut AnyObject, error: *mut NSError| {
            // WebKit supplies live objects for the duration of the completion block.
            let outcome = unsafe {
                if let Some(error) = error.as_ref() {
                    Err(failed("preparing the chapter layout", error))
                } else {
                    value
                        .as_ref()
                        .and_then(|value| value.downcast_ref::<NSNumber>())
                        .map(NSNumber::boolValue)
                        .ok_or_else(|| io::Error::other("WebKit returned no layout result"))
                }
            };
            result.replace(Some(outcome));
        }
    });
    // There are no bridged arguments, and both the web view and the content world
    // are confined to the current main thread.
    unsafe {
        let world = WKContentWorld::defaultClientWorld(mtm);
        web_view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &script,
            None,
            None,
            &world,
            Some(&completion),
        );
    }
    wait(&result, deadline, "preparing the chapter layout")
}

const PREPARE_VIEW: &str = r#"
const root = document.documentElement;
root.style.setProperty('color-scheme', 'light', 'important');
root.style.setProperty('background-color', 'white', 'important');
// Prevent native scrollbar preferences from shrinking the capture viewport.
// Hidden overflow remains scrollable through the host script.
root.style.setProperty('overflow', 'hidden', 'important');
await Promise.all(Array.from(document.images, (image) => {
    image.loading = 'eager';
    return image.decode().catch(() => {});
}));
void root.offsetWidth;
await document.fonts.ready;
window.scrollTo({left: 0, top: 0, behavior: 'instant'});
if (anchor !== null) {
    const element = document.getElementById(anchor);
    if (!element) return false;
    const bounds = element.getBoundingClientRect();
    if (vertical) {
        window.scrollBy({left: bounds.right - root.clientWidth, top: 0, behavior: 'instant'});
    } else {
        window.scrollBy({left: 0, top: bounds.top, behavior: 'instant'});
    }
}
return true;
"#;

fn wait<T>(
    result: &RefCell<Option<io::Result<T>>>,
    deadline: Instant,
    operation: &str,
) -> io::Result<T> {
    let run_loop = NSRunLoop::currentRunLoop();
    loop {
        if let Some(result) = result.take() {
            return result;
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("WebKit timed out while {operation}"),
            ));
        }
        autoreleasepool(|_| run_loop.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01)));
    }
}

fn rect(width: u32, height: u32) -> NSRect {
    NSRect::new(
        NSPoint::ZERO,
        NSSize::new(f64::from(width), f64::from(height)),
    )
}

fn failed(operation: &str, error: &NSError) -> io::Error {
    io::Error::other(format!(
        "WebKit failed while {operation}: {}",
        error.localizedDescription()
    ))
}

fn rgba(image: &NSImage, width: u32, height: u32) -> io::Result<Vec<u8>> {
    // CG draws into a private RGBA buffer whose allocation stays live until the
    // context is dropped. The white fill makes premultiplied RGBA fully opaque.
    let image = unsafe { image.CGImageForProposedRect_context_hints(ptr::null_mut(), None, None) }
        .ok_or_else(|| io::Error::other("the WebKit snapshot contains no bitmap"))?;
    let color = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or_else(|| io::Error::other("could not create the sRGB color space"))?;
    let (pixel_width, pixel_height) = (width as usize, height as usize);
    let stride = pixel_width * 4;
    let mut pixels = vec![0; stride * pixel_height];
    let bitmap = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            pixel_width,
            pixel_height,
            8,
            stride,
            Some(&color),
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
        )
    }
    .ok_or_else(|| io::Error::other("could not create the output bitmap"))?;
    let area = rect(width, height);
    CGContext::set_rgb_fill_color(Some(&bitmap), 1.0, 1.0, 1.0, 1.0);
    CGContext::fill_rect(Some(&bitmap), area);
    CGContext::set_interpolation_quality(Some(&bitmap), CGInterpolationQuality::High);
    CGContext::draw_image(Some(&bitmap), area, Some(&image));
    drop(bitmap);
    Ok(pixels)
}
