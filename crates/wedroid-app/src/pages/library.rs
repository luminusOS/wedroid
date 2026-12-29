use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio};
use relm4::prelude::*;
use relm4::{adw, gtk};

/// Game library. The current MVP shows the empty state and accepts
/// drag-and-drop of APKs (real installation arrives once the AdbWorker
/// is connected to a running device).
pub struct LibraryPage;

#[derive(Debug)]
pub enum LibraryPageMsg {
    ApkDropped(String),
}

#[derive(Debug)]
pub enum LibraryPageOutput {
    Toast(String),
}

#[relm4::component(pub)]
impl SimpleComponent for LibraryPage {
    type Init = ();
    type Input = LibraryPageMsg;
    type Output = LibraryPageOutput;

    view! {
        adw::StatusPage {
            set_icon_name: Some("applications-games-symbolic"),
            set_title: "Empty library",
            set_description: Some(
                "Drop an APK onto this window to install it on the \
                 default device, or create a device in the Devices tab.",
            ),
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = LibraryPage;
        let widgets = view_output!();

        let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        let drop_sender = sender.input_sender().clone();
        drop.connect_drop(move |_, value, _, _| {
            if let Ok(file) = value.get::<gio::File>() {
                if let Some(path) = file.path() {
                    drop_sender.emit(LibraryPageMsg::ApkDropped(path.display().to_string()));
                    return true;
                }
            }
            false
        });
        root.add_controller(drop);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            LibraryPageMsg::ApkDropped(path) => {
                let _ = sender.output(LibraryPageOutput::Toast(format!(
                    "Installing {path} requires a running device"
                )));
            }
        }
    }
}
