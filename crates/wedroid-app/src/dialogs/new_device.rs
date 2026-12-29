use std::path::PathBuf;

use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk};
use wedroid_images::{Arch, ImageEntry, ImportedPackage};
use wedroid_vm::{BootProfile, DeviceConfig, GpuProfile};

const RESOLUTIONS: [(u32, u32); 4] = [(1280, 720), (1920, 1080), (1920, 1440), (2560, 1440)];

/// "New device" dialog (see mockup 02-new-device.svg).
pub struct NewDeviceDialog {
    catalog: Vec<ImageEntry>,
    dialog: adw::Dialog,
    name_row: adw::EntryRow,
    image_row: adw::ComboRow,
    cpu_adj: gtk::Adjustment,
    ram_adj: gtk::Adjustment,
    gpu_row: adw::ComboRow,
    res_row: adw::ComboRow,
    package: Option<PathBuf>,
    importing: bool,
    error: String,
}

#[derive(Debug)]
pub enum NewDeviceDialogMsg {
    ChoosePackage,
    Folder(Result<PathBuf, String>),
    Imported(Box<DeviceConfig>, Result<ImportedPackage, String>),
    OptimizeForGaming,
    Create,
}

#[derive(Debug)]
pub enum NewDeviceDialogOutput {
    Created(
        Box<DeviceConfig>,
        Option<Box<ImageEntry>>,
        Option<ImportedPackage>,
    ),
}

#[relm4::component(pub)]
impl SimpleComponent for NewDeviceDialog {
    type Init = ();
    type Input = NewDeviceDialogMsg;
    type Output = NewDeviceDialogOutput;

    view! {
        adw::Dialog {
            set_title: "New Device",
            set_content_width: 520,
            #[watch]
            set_can_close: !model.importing,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    pack_end = &gtk::Button {
                        set_label: "Create",
                        #[watch]
                        set_sensitive: !model.importing && (model.package.is_some() || !model.catalog.is_empty()),
                        add_css_class: "suggested-action",
                        connect_clicked => NewDeviceDialogMsg::Create,
                    },
                },

                #[wrap(Some)]
                set_content = &adw::PreferencesPage {
                    add = &adw::PreferencesGroup {
                        set_title: "Identity",
                        #[watch]
                        set_sensitive: !model.importing,

                        #[local_ref]
                        name_row -> adw::EntryRow {
                            set_title: "Name",
                        },

                        #[local_ref]
                        image_row -> adw::ComboRow {
                            set_title: "System Image",
                            set_subtitle: "QEMU/libmks-ready qcow2 from wedroid-images",
                            #[watch]
                            set_visible: model.package.is_none() && !model.catalog.is_empty(),
                        },

                        adw::ActionRow {
                            #[watch]
                            set_title: if model.package.is_some() { "x86_64 · KVM" } else { "QEMU Package" },
                            #[watch]
                            set_subtitle: &model.package.as_ref().map_or_else(
                                || "Choose an extracted x86_64 package for QEMU q35".to_owned(),
                                |path| path.display().to_string(),
                            ),
                            set_use_markup: false,
                            add_suffix = &gtk::Button {
                                #[watch]
                                set_label: if model.package.is_some() { "Clear" } else { "Choose Folder…" },
                                set_valign: gtk::Align::Center,
                                connect_clicked => NewDeviceDialogMsg::ChoosePackage,
                            },
                        },
                        gtk::Label {
                            #[watch]
                            set_visible: model.importing || !model.error.is_empty(),
                            #[watch]
                            set_label: if model.importing { "Verifying and copying the package…" } else { &model.error },
                            set_wrap: true,
                            set_margin_top: 8,
                        },
                    },

                    add = &adw::PreferencesGroup {
                        set_title: "Hardware",
                        #[watch]
                        set_sensitive: !model.importing,

                        adw::SpinRow {
                            set_title: "Virtual CPUs",
                            set_adjustment: Some(&model.cpu_adj),
                        },

                        adw::SpinRow {
                            set_title: "Memory (MiB)",
                            set_adjustment: Some(&model.ram_adj),
                        },

                        #[local_ref]
                        gpu_row -> adw::ComboRow {
                            set_title: "GPU Profile",
                            set_subtitle: "Venus needs Vulkan drivers on the host and guest. Choose 2D if the display stays blank.",
                        },

                        #[local_ref]
                        res_row -> adw::ComboRow {
                            set_title: "Resolution",
                        },

                    },

                    add = &adw::PreferencesGroup {
                        #[watch]
                        set_sensitive: !model.importing,
                        gtk::Button {
                            set_label: "Optimize for Gaming",
                            set_halign: gtk::Align::Center,
                            add_css_class: "pill",
                            set_tooltip_text: Some(
                                "Use VirGL and Venus with at least 4 virtual CPUs and 6 GiB of memory",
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
        let mut catalog = wedroid_images::builtin_catalog().unwrap_or_default();
        catalog.retain(|entry| entry.arch == Arch::X86_64);

        let image_names: Vec<&str> = catalog.iter().map(|e| e.name.as_str()).collect();
        let image_row = adw::ComboRow::new();
        image_row.set_model(Some(&gtk::StringList::new(&image_names)));

        let gpu_row = adw::ComboRow::new();
        gpu_row.set_model(Some(&gtk::StringList::new(&[
            "Compatibility (VirGL)",
            "VirGL + Venus (Vulkan)",
            "2D (Software)",
            "gfxstream (Rutabaga)",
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
            package: None,
            importing: false,
            error: String::new(),
        };

        let name_row = model.name_row.clone();
        let image_row = model.image_row.clone();
        let gpu_row = model.gpu_row.clone();
        let res_row = model.res_row.clone();
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            NewDeviceDialogMsg::ChoosePackage => {
                self.error.clear();
                if self.package.take().is_some() {
                    return;
                }
                let parent = self.dialog.root().and_downcast::<gtk::Window>();
                let chooser = gtk::FileDialog::builder()
                    .title("Choose QEMU Package Folder")
                    .build();
                let input = sender.input_sender().clone();
                relm4::spawn_local(async move {
                    let Ok(folder) = chooser.select_folder_future(parent.as_ref()).await else {
                        return;
                    };
                    let Some(path) = folder.path() else {
                        input.emit(NewDeviceDialogMsg::Folder(Err(
                            "Choose a local folder".into()
                        )));
                        return;
                    };
                    relm4::spawn_blocking(move || {
                        let result = wedroid_images::package_arch(&path)
                            .map(|_| path)
                            .map_err(|e| e.to_string());
                        input.emit(NewDeviceDialogMsg::Folder(result));
                    });
                });
            }
            NewDeviceDialogMsg::Folder(Ok(package)) => {
                if self.name_row.text().trim().is_empty() {
                    self.name_row.set_text("Android x86_64");
                }
                self.package = Some(package);
            }
            NewDeviceDialogMsg::Folder(Err(error)) => self.error = error,
            NewDeviceDialogMsg::Imported(mut cfg, result) => {
                self.importing = false;
                match result {
                    Ok(package) => {
                        cfg.image = package.disk();
                        cfg.boot = BootProfile::X86_64 {
                            cmdline: package.cmdline.clone(),
                            nvme: package.nvme,
                        };
                        self.package = None;
                        self.name_row.set_text("");
                        let _ =
                            sender.output(NewDeviceDialogOutput::Created(cfg, None, Some(package)));
                        self.dialog.close();
                    }
                    Err(error) => self.error = error,
                }
            }
            NewDeviceDialogMsg::OptimizeForGaming => {
                let mut preset = DeviceConfig::new("", "");
                preset.cpus = self.cpu_adj.value() as u32;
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
                        "Android Device".into()
                    } else {
                        trimmed
                    }
                };
                let entry = self
                    .catalog
                    .get(self.image_row.selected() as usize)
                    .cloned();
                let data_dir = dirs::data_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("wedroid");

                let mut cfg = DeviceConfig::new(name, "");
                if cfg.slug().is_empty()
                    || data_dir
                        .join("devices")
                        .join(format!("{}.json", cfg.slug()))
                        .exists()
                {
                    self.error = "Choose a unique device name containing letters or numbers".into();
                    return;
                }
                if let Some(entry) = &entry {
                    cfg.image = data_dir.join("images").join(entry.file_name());
                }
                match self.gpu_row.selected() {
                    1 => cfg.optimize_for_gaming(),
                    2 => cfg.gpu = GpuProfile::Software,
                    3 => cfg.gpu = GpuProfile::Gaming,
                    _ => cfg.gpu = GpuProfile::Compatibility,
                }
                cfg.cpus = self.cpu_adj.value() as u32;
                cfg.ram_mib = self.ram_adj.value() as u32;
                cfg.resolution = RESOLUTIONS
                    .get(self.res_row.selected() as usize)
                    .copied()
                    .unwrap_or((1280, 720));
                if let Some(folder) = self.package.clone() {
                    self.importing = true;
                    self.error.clear();
                    let input = sender.input_sender().clone();
                    relm4::spawn_blocking(move || {
                        let result =
                            wedroid_images::import_package(&folder, &data_dir.join("disks"))
                                .map_err(|e| e.to_string());
                        input.emit(NewDeviceDialogMsg::Imported(Box::new(cfg), result));
                    });
                    return;
                }
                cfg.arm_translation = entry.as_ref().is_some_and(|e| e.arm_translation.is_some());

                let _ = sender.output(NewDeviceDialogOutput::Created(
                    Box::new(cfg),
                    entry.map(Box::new),
                    None,
                ));
                self.dialog.close();
            }
        }
    }
}
