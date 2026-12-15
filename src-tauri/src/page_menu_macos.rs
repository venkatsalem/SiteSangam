//! Adds a "Copy current URL" command to the page's right-click menu on macOS.
//!
//! `wry`'s web view class is a `WKWebView` subclass, so its `willOpenMenu:withEvent:` is wrapped
//! to put the command first, and the command's action is added to the same class.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::ffi::{
    class_addMethod, class_getInstanceMethod, class_replaceMethod, method_getImplementation,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel, MainThreadMarker};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{NSString, NSURL};

type WillOpenMenuImp = unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);

static INSTALLED: AtomicBool = AtomicBool::new(false);
static mut ORIGINAL: Option<WillOpenMenuImp> = None;

/// Safe to call more than once. The class only exists after `wry` has built a web view.
pub fn install() {
    if INSTALLED.load(Ordering::SeqCst) {
        return;
    }
    unsafe {
        let Some(class) = crate::downloads_macos::find_wry_class("WryWebView") else {
            eprintln!("Warning: page menu command unavailable (class not found).");
            return;
        };
        let class_ptr = class as *const AnyClass as *mut AnyClass;
        let will_open = sel!(willOpenMenu:withEvent:);
        let method = class_getInstanceMethod(class as *const AnyClass, will_open);
        if method.is_null() {
            return;
        }
        let Some(original) = method_getImplementation(method) else {
            return;
        };
        ORIGINAL = Some(std::mem::transmute::<Imp, WillOpenMenuImp>(original));
        let replacement: WillOpenMenuImp = will_open_menu;
        class_replaceMethod(
            class_ptr,
            will_open,
            std::mem::transmute::<WillOpenMenuImp, Imp>(replacement),
            c"v@:@@".as_ptr(),
        );
        let copy: unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) = copy_current_url;
        class_addMethod(
            class_ptr,
            sel!(sitesangamCopyCurrentURL:),
            std::mem::transmute::<unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject), Imp>(
                copy,
            ),
            c"v@:@".as_ptr(),
        );
        INSTALLED.store(true, Ordering::SeqCst);
    }
}

unsafe extern "C" fn will_open_menu(
    this: *mut AnyObject,
    cmd: Sel,
    menu: *mut AnyObject,
    event: *mut AnyObject,
) {
    #[allow(static_mut_refs)]
    if let Some(original) = ORIGINAL {
        original(this, cmd, menu, event);
    }
    let (Some(menu), Some(mtm)) = ((menu as *mut NSMenu).as_ref(), MainThreadMarker::new()) else {
        return;
    };
    let item = NSMenuItem::initWithTitle_action_keyEquivalent(
        mtm.alloc::<NSMenuItem>(),
        &NSString::from_str("Copy current URL"),
        Some(sel!(sitesangamCopyCurrentURL:)),
        &NSString::from_str(""),
    );
    let target = this as *mut c_void as *mut AnyObject;
    item.setTarget(target.as_ref());
    menu.insertItem_atIndex(&item, 0);
    menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 1);
}

unsafe extern "C" fn copy_current_url(this: *mut AnyObject, _cmd: Sel, _sender: *mut AnyObject) {
    let Some(webview) = this.as_ref() else {
        return;
    };
    let url: Option<Retained<NSURL>> = msg_send![webview, URL];
    let Some(url) = url else {
        return;
    };
    let Some(text) = url.absoluteString() else {
        return;
    };
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        let _ = clipboard.set_text(text.to_string());
    }
}
