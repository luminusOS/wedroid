use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk};
use wedroid_images::ImageEntry;
use wedroid_vm::{DeviceConfig, GpuProfile};

const RESOLUTIONS: [(u32, u32); 3] = [(1280, 720), (1920, 1080), (2560, 1440)];

/// Diálogo "Novo dispositivo" (ver mockup 02-novo-dispositivo.svg).
pub struct NewDeviceDialog {
    catalog: Vec<ImageEntry>,
    dialog: adw::Dialog,
    name_row: adw::EntryRow,
    image_row: adw::ComboRow,
    cpu_adj: gtk::Adjustment,
    ram_adj: gtk::Adjustment,
    gpu_row: adw::ComboRow,
    res_row: adw::ComboRow,
    arm_row: adw::SwitchRow,
}

#[derive(Debug)]
pub enum NewDeviceDialogMsg {
    OptimizeForGaming,
    Create,
}

#[derive(Debug)]
pub enum NewDeviceDialogOutput {
    Created(DeviceConfig),
}

#[relm4::component(pub)]
impl SimpleComponent for NewDeviceDialog {
    type Init = ();
    type Input = NewDeviceDialogMsg;
    type Output = NewDeviceDialogOutput;

    view! {
        adw::Dialog {
            set_title: "Novo dispositivo",
            set_content_width: 520,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    pack_end = &gtk::Button {
                        set_label: "Criar",
                        add_css_class: "suggested-action",
                        connect_clicked => NewDeviceDialogMsg::Create,
                    },
                },

                #[wrap(Some)]
                set_content = &adw::PreferencesPage {
                    add = &adw::PreferencesGroup {
                        set_title: "Identidade",

                        #[local_ref]
                        name_row -> adw::EntryRow {
                            set_title: "Nome",
                        },

                        #[local_ref]
                        image_row -> adw::ComboRow {
                            set_title: "Imagem do sistema",
                            set_subtitle: "Catálogo com download verificado (sha256)",
                        },
                    },

                    add = &adw::PreferencesGroup {
                        set_title: "Hardware",

                        adw::SpinRow {
                            set_title: "CPUs virtuais",
                            set_adjustment: Some(&model.cpu_adj),
                        },

                        adw::SpinRow {
                            set_title: "Memória (MiB)",
                            set_adjustment: Some(&model.ram_adj),
                        },

                        #[local_ref]
                        gpu_row -> adw::ComboRow {
                            set_title: "Perfil de GPU",
                            set_subtitle: "Jogos usa gfxstream; Compatibilidade usa VirGL/Venus",
                        },

                        #[local_ref]
                        res_row -> adw::ComboRow {
                            set_title: "Resolução",
                        },

                        #[local_ref]
                        arm_row -> adw::SwitchRow {
                            set_title: "Tradução ARM",
                            set_subtitle: "libndk/libhoudini para apps somente-ARM",
                        },
                    },

                    add = &adw::PreferencesGroup {
                        gtk::Button {
                            set_label: "Otimizar para jogos",
                            set_halign: gtk::Align::Center,
                            add_css_class: "pill",
                            set_tooltip_text: Some(
                                "Mais CPU/RAM e GPU gfxstream — preset recomendado para jogos 3D",
                            ),
                            connect_clicked => NewDeviceDialogMsg::OptimizeForGaming,
                        },
                    },
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let catalog = wedroid_images::builtin_catalog().unwrap_or_default();

        let image_names: Vec<&str> = catalog.iter().map(|e| e.name.as_str()).collect();
        let image_row = adw::ComboRow::new();
        image_row.set_model(Some(&gtk::StringList::new(&image_names)));

        let gpu_row = adw::ComboRow::new();
        gpu_row.set_model(Some(&gtk::StringList::new(&[
            "Compatibilidade (VirGL/Venus)",
            "Jogos (gfxstream)",
        ])));

        let res_labels: Vec<String> = RESOLUTIONS
            .iter()
            .map(|(w, h)| format!("{w} × {h}"))
            .collect();
        let res_refs: Vec<&str> = res_labels.iter().map(String::as_str).collect();
        let res_row = adw::ComboRow::new();
        res_row.set_model(Some(&gtk::StringList::new(&res_refs)));

        let model = NewDeviceDialog {
            catalog,
            dialog: root.clone(),
            name_row: adw::EntryRow::new(),
            image_row,
            cpu_adj: gtk::Adjustment::new(4.0, 1.0, 32.0, 1.0, 2.0, 0.0),
            ram_adj: gtk::Adjustment::new(4096.0, 1024.0, 65536.0, 512.0, 1024.0, 0.0),
            gpu_row,
            res_row,
            arm_row: adw::SwitchRow::new(),
        };

        let name_row = model.name_row.clone();
        let image_row = model.image_row.clone();
        let gpu_row = model.gpu_row.clone();
        let res_row = model.res_row.clone();
        let arm_row = model.arm_row.clone();
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            NewDeviceDialogMsg::OptimizeForGaming => {
                let mut preset = DeviceConfig::new("", "");
                preset.ram_mib = self.ram_adj.value() as u32;
                preset.optimize_for_gaming();
                self.cpu_adj.set_value(preset.cpus as f64);
                self.ram_adj.set_value(preset.ram_mib as f64);
                self.gpu_row.set_selected(1);
            }
            NewDeviceDialogMsg::Create => {
                let name = {
                    let text = self.name_row.text();
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() {
                        "Dispositivo Android".into()
                    } else {
                        trimmed
                    }
                };
                let image_entry = self.catalog.get(self.image_row.selected() as usize);
                let image_path = dirs::data_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("wedroid")
                    .join("images")
                    .join(format!(
                        "{}.qcow2",
                        image_entry.map(|e| e.id.as_str()).unwrap_or("android")
                    ));

                let mut cfg = DeviceConfig::new(name, image_path);
                cfg.cpus = self.cpu_adj.value() as u32;
                cfg.ram_mib = self.ram_adj.value() as u32;
                cfg.gpu = if self.gpu_row.selected() == 1 {
                    GpuProfile::Gaming
                } else {
                    GpuProfile::Compatibility
                };
                cfg.resolution = RESOLUTIONS
                    .get(self.res_row.selected() as usize)
                    .copied()
                    .unwrap_or((1280, 720));
                cfg.arm_translation = self.arm_row.is_active();

                let _ = sender.output(NewDeviceDialogOutput::Created(cfg));
                self.dialog.close();
            }
        }
    }
}
