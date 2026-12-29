//! Minimal safe wrappers for libmks.
//!
//! This crate intentionally exposes only the pieces WeDroid needs first:
//! `MksSession`, `MksScreen`, `MksDisplay` and `MksTouchable`.

use std::ptr;

use gio::prelude::*;
use glib::translate::*;
use gtk4 as gtk;

pub use mks_sys as ffi;

glib::wrapper! {
    #[doc(alias = "MksDevice")]
    pub struct Device(Object<ffi::MksDevice, ffi::MksDeviceClass>);

    match fn {
        type_ => || ffi::mks_device_get_type(),
    }
}

glib::wrapper! {
    #[doc(alias = "MksDisplay")]
    pub struct Display(Object<ffi::MksDisplay, ffi::MksDisplayClass>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;

    match fn {
        type_ => || ffi::mks_display_get_type(),
    }
}

glib::wrapper! {
    #[doc(alias = "MksScreen")]
    pub struct Screen(Object<ffi::MksScreen, ffi::MksScreenClass>) @extends Device;

    match fn {
        type_ => || ffi::mks_screen_get_type(),
    }
}

glib::wrapper! {
    #[doc(alias = "MksSession")]
    pub struct Session(Object<ffi::MksSession, ffi::MksSessionClass>);

    match fn {
        type_ => || ffi::mks_session_get_type(),
    }
}

glib::wrapper! {
    #[doc(alias = "MksTouchable")]
    pub struct Touchable(Object<ffi::MksTouchable, ffi::MksTouchableClass>) @extends Device;

    match fn {
        type_ => || ffi::mks_touchable_get_type(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchEventKind {
    Begin,
    Update,
    End,
    Cancel,
}

impl TouchEventKind {
    fn to_ffi(self) -> ffi::MksTouchEventKind {
        match self {
            Self::Begin => ffi::MKS_TOUCH_EVENT_BEGIN,
            Self::Update => ffi::MKS_TOUCH_EVENT_UPDATE,
            Self::End => ffi::MKS_TOUCH_EVENT_END,
            Self::Cancel => ffi::MKS_TOUCH_EVENT_CANCEL,
        }
    }
}

pub fn init() {
    unsafe { ffi::mks_init() }
}

impl Display {
    #[doc(alias = "mks_display_new")]
    pub fn new() -> Self {
        if !gtk::is_initialized_main_thread() {
            gtk::init().expect("GTK initialization failed");
        }
        init();
        unsafe { gtk::Widget::from_glib_none(ffi::mks_display_new()).unsafe_cast() }
    }

    #[doc(alias = "mks_display_get_screen")]
    pub fn screen(&self) -> Option<Screen> {
        unsafe { from_glib_none(ffi::mks_display_get_screen(self.to_glib_none().0)) }
    }

    #[doc(alias = "mks_display_set_screen")]
    pub fn set_screen(&self, screen: Option<&Screen>) {
        unsafe {
            ffi::mks_display_set_screen(
                self.to_glib_none().0,
                screen
                    .map(|screen| screen.to_glib_none().0)
                    .unwrap_or(ptr::null_mut()),
            );
        }
    }
}

impl Default for Display {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    #[doc(alias = "mks_screen_get_touchable")]
    pub fn touchable(&self) -> Option<Touchable> {
        unsafe { from_glib_none(ffi::mks_screen_get_touchable(self.to_glib_none().0)) }
    }

    #[doc(alias = "mks_screen_get_width")]
    pub fn width(&self) -> u32 {
        unsafe { ffi::mks_screen_get_width(self.to_glib_none().0) }
    }

    #[doc(alias = "mks_screen_get_height")]
    pub fn height(&self) -> u32 {
        unsafe { ffi::mks_screen_get_height(self.to_glib_none().0) }
    }
}

impl Session {
    #[doc(alias = "mks_session_new_for_connection_sync")]
    pub fn new_for_connection(
        connection: &impl IsA<gio::DBusConnection>,
    ) -> Result<Self, glib::Error> {
        init();
        unsafe {
            let mut error = ptr::null_mut();
            let session = ffi::mks_session_new_for_connection_sync(
                connection.as_ref().to_glib_none().0,
                ptr::null_mut(),
                &mut error,
            );
            if !error.is_null() {
                return Err(from_glib_full(error));
            }
            Option::<Self>::from_glib_full(session).ok_or_else(|| {
                glib::Error::new(
                    gio::IOErrorEnum::Failed,
                    "libmks returned no session for the D-Bus connection",
                )
            })
        }
    }

    #[doc(alias = "mks_session_ref_screen")]
    pub fn screen(&self) -> Option<Screen> {
        unsafe { from_glib_full(ffi::mks_session_ref_screen(self.to_glib_none().0)) }
    }
}

impl Touchable {
    #[doc(alias = "mks_touchable_get_max_slots")]
    pub fn max_slots(&self) -> i32 {
        unsafe { ffi::mks_touchable_get_max_slots(self.to_glib_none().0) }
    }

    #[doc(alias = "mks_touchable_send_event_sync")]
    pub fn send_event(
        &self,
        kind: TouchEventKind,
        slot: u64,
        x: f64,
        y: f64,
    ) -> Result<bool, glib::Error> {
        unsafe {
            let mut error = ptr::null_mut();
            let ok = ffi::mks_touchable_send_event_sync(
                self.to_glib_none().0,
                kind.to_ffi(),
                slot,
                x,
                y,
                ptr::null_mut(),
                &mut error,
            );
            if !error.is_null() {
                return Err(from_glib_full(error));
            }
            Ok(from_glib(ok))
        }
    }
}

#[cfg(test)]
mod tests {
    use glib::types::StaticType;

    use super::*;

    #[test]
    fn wrapper_types_register() {
        init();
        assert!(Session::static_type().is_valid());
        assert!(Screen::static_type().is_valid());
        assert!(Display::static_type().is_valid());
        assert!(Touchable::static_type().is_valid());
    }
}
