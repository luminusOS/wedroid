use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk, Controller};

use crate::pages::game::{GamePage, GamePageMsg};
use crate::pages::images::{ImagesPage, ImagesPageOutput};

const CHOOSE_IMAGE: &str = "Choose an image";

pub struct App {
    images: Controller<ImagesPage>,
    game: Controller<GamePage>,
    toaster: adw::ToastOverlay,
    stack: adw::ViewStack,
    kvm_ok: bool,
    subtitle: String,
    on_game: bool,
}

#[derive(Debug)]
pub enum AppMsg {
    Toast(String),
    OpenGame {
        device: String,
        qmp_socket: std::path::PathBuf,
    },
    ShowGame {
        device: String,
        qmp_socket: std::path::PathBuf,
    },
    GameStopped,
    ShowImages,
}

#[relm4::component(pub)]
impl SimpleComponent for App {
    type Init = ();
    type Input = AppMsg;
    type Output = ();

    view! {
        adw::ApplicationWindow {
            set_title: Some("WeDroid"),
            set_default_size: (900, 640),

            #[local_ref]
            toaster -> adw::ToastOverlay {
                adw::ToolbarView {
                    add_top_bar = &adw::HeaderBar {
                        pack_start = &gtk::Button {
                            set_icon_name: "go-previous-symbolic",
                            set_tooltip_text: Some("Back to images"),
                            add_css_class: "flat",
                            #[watch]
                            set_visible: model.on_game,
                            connect_clicked => AppMsg::ShowImages,
                        },

                        #[wrap(Some)]
                        set_title_widget = &adw::WindowTitle {
                            set_title: "WeDroid",
                            #[watch]
                            set_subtitle: &model.subtitle,
                        },

                        pack_end = &gtk::Label {
                            set_label: "KVM unavailable",
                            set_tooltip_text: Some(
                                "WeDroid requires an x86_64 host with access to /dev/kvm",
                            ),
                            add_css_class: "error",
                            add_css_class: "heading",
                            #[watch]
                            set_visible: !model.kvm_ok,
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
        let images =
            ImagesPage::builder()
                .launch(())
                .forward(sender.input_sender(), |out| match out {
                    ImagesPageOutput::Toast(text) => AppMsg::Toast(text),
                    ImagesPageOutput::OpenGame { device, qmp_socket } => {
                        AppMsg::OpenGame { device, qmp_socket }
                    }
                    ImagesPageOutput::ShowGame { device, qmp_socket } => {
                        AppMsg::ShowGame { device, qmp_socket }
                    }
                    ImagesPageOutput::GameStopped => AppMsg::GameStopped,
                });
        let game = GamePage::builder().launch(()).detach();

        let model = App {
            images,
            game,
            toaster: adw::ToastOverlay::new(),
            stack: adw::ViewStack::new(),
            kvm_ok: wedroid_vm::kvm_available(),
            subtitle: CHOOSE_IMAGE.into(),
            on_game: false,
        };
        let toaster = model.toaster.clone();
        let widgets = view_output!();
        model
            .stack
            .add_titled(model.images.widget(), Some("images"), "Images");
        model
            .stack
            .add_titled(model.game.widget(), Some("game"), "Game");
        model.stack.set_visible_child_name("images");

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, _sender: ComponentSender<Self>) {
        match msg {
            AppMsg::Toast(text) => {
                self.toaster.add_toast(adw::Toast::new(&text));
            }
            AppMsg::OpenGame { device, qmp_socket } | AppMsg::ShowGame { device, qmp_socket } => {
                self.stack.set_visible_child_name("game");
                self.on_game = true;
                self.subtitle = device.clone();
                self.game.emit(GamePageMsg::Connect {
                    device,
                    socket: qmp_socket,
                });
            }
            AppMsg::ShowImages | AppMsg::GameStopped => {
                self.stack.set_visible_child_name("images");
                self.on_game = false;
                self.subtitle = CHOOSE_IMAGE.into();
                self.game.emit(GamePageMsg::Disconnect);
            }
        }
    }
}
