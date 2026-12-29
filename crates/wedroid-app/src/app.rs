use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk, Controller};

use crate::pages::devices::{DevicesPage, DevicesPageOutput};
use crate::pages::game::{GamePage, GamePageMsg};
use crate::pages::library::{LibraryPage, LibraryPageOutput};

pub struct App {
    devices: Controller<DevicesPage>,
    game: Controller<GamePage>,
    library: Controller<LibraryPage>,
    toaster: adw::ToastOverlay,
    stack: adw::ViewStack,
    kvm_ok: bool,
}

#[derive(Debug)]
pub enum AppMsg {
    Toast(String),
    OpenGame {
        device: String,
        qmp_socket: std::path::PathBuf,
    },
}

#[relm4::component(pub)]
impl SimpleComponent for App {
    type Init = ();
    type Input = AppMsg;
    type Output = ();

    view! {
        adw::ApplicationWindow {
            set_title: Some("WeDroid"),
            set_default_size: (1024, 700),

            #[local_ref]
            toaster -> adw::ToastOverlay {
                adw::ToolbarView {
                    add_top_bar = &adw::HeaderBar {
                        #[name = "switcher"]
                        #[wrap(Some)]
                        set_title_widget = &adw::ViewSwitcher {
                            set_policy: adw::ViewSwitcherPolicy::Wide,
                        },

                        pack_start = &gtk::Label {
                            set_label: if model.kvm_ok { "KVM available" } else { "KVM unavailable" },
                            set_tooltip_text: Some(if model.kvm_ok {
                                "Hardware acceleration available (/dev/kvm)"
                            } else {
                                "WeDroid requires an x86_64 host with access to /dev/kvm"
                            }),
                            add_css_class: if model.kvm_ok { "success" } else { "error" },
                            add_css_class: "heading",
                        },
                    },

                    set_content: Some(&model.stack),
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let devices = DevicesPage::builder()
            .launch(())
            .forward(sender.input_sender(), |out| match out {
                DevicesPageOutput::Toast(text) => AppMsg::Toast(text),
                DevicesPageOutput::GameStarted { device, qmp_socket } => {
                    AppMsg::OpenGame { device, qmp_socket }
                }
            });
        let game = GamePage::builder().launch(()).detach();
        let library = LibraryPage::builder()
            .launch(())
            .forward(sender.input_sender(), |out| match out {
                LibraryPageOutput::Toast(text) => AppMsg::Toast(text),
            });

        let model = App {
            devices,
            game,
            library,
            toaster: adw::ToastOverlay::new(),
            stack: adw::ViewStack::new(),
            kvm_ok: wedroid_vm::kvm_available(),
        };
        let toaster = model.toaster.clone();
        let widgets = view_output!();
        model.stack.add_titled_with_icon(
            model.library.widget(),
            Some("library"),
            "Library",
            "applications-games-symbolic",
        );
        model.stack.add_titled_with_icon(
            model.devices.widget(),
            Some("devices"),
            "Devices",
            "computer-symbolic",
        );
        model.stack.add_titled_with_icon(
            model.game.widget(),
            Some("game"),
            "Game",
            "input-gaming-symbolic",
        );
        widgets.switcher.set_stack(Some(&model.stack));

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, _sender: ComponentSender<Self>) {
        match msg {
            AppMsg::Toast(text) => {
                self.toaster.add_toast(adw::Toast::new(&text));
            }
            AppMsg::OpenGame { device, qmp_socket } => {
                self.stack.set_visible_child_name("game");
                self.toaster
                    .add_toast(adw::Toast::new(&format!("Opening \"{device}\" in Game")));
                self.game.emit(GamePageMsg::Connect {
                    device,
                    socket: qmp_socket,
                });
            }
        }
    }
}
