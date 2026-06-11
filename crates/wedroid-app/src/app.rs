use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk, Controller};

use crate::pages::devices::{DevicesPage, DevicesPageOutput};
use crate::pages::library::{LibraryPage, LibraryPageOutput};

pub struct App {
    devices: Controller<DevicesPage>,
    library: Controller<LibraryPage>,
    toaster: adw::ToastOverlay,
    kvm_ok: bool,
}

#[derive(Debug)]
pub enum AppMsg {
    Toast(String),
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
                            set_label: if model.kvm_ok { "KVM ativo" } else { "KVM indisponível" },
                            set_tooltip_text: Some(if model.kvm_ok {
                                "Aceleração de hardware disponível (/dev/kvm)"
                            } else {
                                "Sem acesso a /dev/kvm — a emulação será inviável para jogos"
                            }),
                            add_css_class: if model.kvm_ok { "success" } else { "error" },
                            add_css_class: "heading",
                        },
                    },

                    #[wrap(Some)]
                    #[name = "stack"]
                    set_content = &adw::ViewStack {},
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
            });
        let library = LibraryPage::builder()
            .launch(())
            .forward(sender.input_sender(), |out| match out {
                LibraryPageOutput::Toast(text) => AppMsg::Toast(text),
            });

        let model = App {
            devices,
            library,
            toaster: adw::ToastOverlay::new(),
            kvm_ok: wedroid_vm::kvm_available(),
        };
        let toaster = model.toaster.clone();
        let widgets = view_output!();
        widgets.stack.add_titled_with_icon(
            model.library.widget(),
            Some("library"),
            "Biblioteca",
            "applications-games-symbolic",
        );
        widgets.stack.add_titled_with_icon(
            model.devices.widget(),
            Some("devices"),
            "Dispositivos",
            "computer-symbolic",
        );
        widgets.switcher.set_stack(Some(&widgets.stack));

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, _sender: ComponentSender<Self>) {
        match msg {
            AppMsg::Toast(text) => {
                self.toaster.add_toast(adw::Toast::new(&text));
            }
        }
    }
}
