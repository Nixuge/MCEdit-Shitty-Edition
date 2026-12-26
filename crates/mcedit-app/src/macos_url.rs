//! macOS AppleEvent receiver for `mcedit://` URLs (`GURL`) and Finder Open-With / Dock drops (`odoc`).
//! Captures both cold-start launch events and events arriving while the app is already running,
//! forwarding them into winit's `EventLoopProxy<UserEvent>`.

use crate::app::UserEvent;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{ClassType, define_class, msg_send, sel};
use parking_lot::Mutex;
use std::ffi::{CStr, c_char};
use std::sync::OnceLock;
use winit::event_loop::EventLoopProxy;

const K_INTERNET_EVENT_CLASS: u32 = u32::from_be_bytes(*b"GURL");
const K_AE_GET_URL: u32 = u32::from_be_bytes(*b"GURL");
const K_CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const K_AE_OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

static EVENT_PROXY: OnceLock<Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();

fn emit_external_open(raw: String) {
    if let Some(m) = EVENT_PROXY.get() {
        let _ = m.lock().send_event(UserEvent::ExternalOpen(raw));
    }
}

unsafe fn nsstring_to_rust(ns_str: *mut AnyObject) -> Option<String> {
    if ns_str.is_null() {
        return None;
    }
    let ptr: *const c_char = unsafe { msg_send![ns_str, UTF8String] };
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_str().ok()?.to_string();
    (!s.is_empty()).then_some(s)
}

unsafe fn extract_descriptor_path_or_url(desc: *mut AnyObject) -> Option<String> {
    if desc.is_null() {
        return None;
    }
    // Prefer `fileURLValue.path` for file descriptors (Finder Open-With / `open -a`)
    let file_url: *mut AnyObject = unsafe { msg_send![desc, fileURLValue] };
    if !file_url.is_null() {
        let path_ns: *mut AnyObject = unsafe { msg_send![file_url, path] };
        if let Some(p) = unsafe { nsstring_to_rust(path_ns) } {
            return Some(p);
        }
    }
    let raw_ns: *mut AnyObject = unsafe { msg_send![desc, stringValue] };
    unsafe { nsstring_to_rust(raw_ns) }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "McEditAppleEventHandler"]
    struct McEditAppleEventHandler;

    impl McEditAppleEventHandler {
        #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
        fn handle_get_url(&self, event: *mut AnyObject, _reply: *mut AnyObject) {
            if event.is_null() {
                return;
            }
            unsafe {
                let desc: *mut AnyObject =
                    msg_send![event, paramDescriptorForKeyword: KEY_DIRECT_OBJECT];
                if !desc.is_null() {
                    let ns_str: *mut AnyObject = msg_send![desc, stringValue];
                    if let Some(url) = nsstring_to_rust(ns_str) {
                        emit_external_open(url);
                    }
                }
            }
        }

        #[unsafe(method(handleOpenDocsEvent:withReplyEvent:))]
        fn handle_open_docs(&self, event: *mut AnyObject, _reply: *mut AnyObject) {
            if event.is_null() {
                return;
            }
            unsafe {
                let desc: *mut AnyObject =
                    msg_send![event, paramDescriptorForKeyword: KEY_DIRECT_OBJECT];
                if desc.is_null() {
                    return;
                }
                let count: isize = msg_send![desc, numberOfItems];
                if count > 0 {
                    // Take the first opened world/document
                    let item: *mut AnyObject = msg_send![desc, descriptorAtIndex: 1isize];
                    if let Some(s) = extract_descriptor_path_or_url(item) {
                        emit_external_open(s);
                    }
                } else if let Some(s) = extract_descriptor_path_or_url(desc) {
                    emit_external_open(s);
                }
            }
        }
    }
);

/// Keeps the registered Objective-C AppleEvent handler alive for the duration of the app.
pub struct MacosUrlHandler {
    _handler: Retained<McEditAppleEventHandler>,
}

impl MacosUrlHandler {
    pub fn install(proxy: EventLoopProxy<UserEvent>) -> Option<Self> {
        let _ = EVENT_PROXY.set(Mutex::new(proxy));
        unsafe {
            let mgr_cls = AnyClass::get(c"NSAppleEventManager")?;
            let mgr: *mut AnyObject = msg_send![mgr_cls, sharedAppleEventManager];
            if mgr.is_null() {
                return None;
            }
            let handler: Retained<McEditAppleEventHandler> =
                msg_send![McEditAppleEventHandler::class(), new];
            let handler_ptr: *const McEditAppleEventHandler = &*handler;
            let _: () = msg_send![
                mgr,
                setEventHandler: handler_ptr,
                andSelector: sel!(handleGetURLEvent:withReplyEvent:),
                forEventClass: K_INTERNET_EVENT_CLASS,
                andEventID: K_AE_GET_URL,
            ];
            let _: () = msg_send![
                mgr,
                setEventHandler: handler_ptr,
                andSelector: sel!(handleOpenDocsEvent:withReplyEvent:),
                forEventClass: K_CORE_EVENT_CLASS,
                andEventID: K_AE_OPEN_DOCUMENTS,
            ];
            Some(Self { _handler: handler })
        }
    }
}
