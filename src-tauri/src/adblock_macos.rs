//! Compiles the filter lists into a WebKit content rule list and attaches it to site views.
//! WebKit does the matching itself. Everything here runs on the main thread.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSError, NSString};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKUserContentController};
use tauri::webview::PlatformWebview;

thread_local! {
    static RULES: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
}

/// Replaces the current rules (`None` turns blocking off), then calls `done`.
pub fn set_rules(json: Option<String>, done: impl Fn() + 'static) {
    let store = MainThreadMarker::new()
        .and_then(|mtm| unsafe { WKContentRuleListStore::defaultStore(mtm) });
    let (Some(json), Some(store)) = (json, store) else {
        RULES.with(|rules| *rules.borrow_mut() = None);
        done();
        return;
    };

    let handler = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() } {
            eprintln!(
                "Warning: could not compile ad blocking rules: {}",
                error.localizedDescription()
            );
        }
        RULES.with(|rules| *rules.borrow_mut() = unsafe { Retained::retain(list) });
        done();
    });
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str("sitesangam-adblock")),
            Some(&NSString::from_str(&json)),
            Some(&handler),
        );
    }
}

/// Gives one site view the current rules.
pub fn attach(platform: &PlatformWebview) {
    let Some(controller) =
        (unsafe { platform.controller().cast::<WKUserContentController>().as_ref() })
    else {
        return;
    };
    unsafe { controller.removeAllContentRuleLists() };
    RULES.with(|rules| {
        if let Some(rules) = rules.borrow().as_ref() {
            unsafe { controller.addContentRuleList(rules) };
        }
    });
}
