use std::collections::{HashMap, HashSet};
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::factory::{DynamicIndex, FactoryComponent, FactorySender, FactoryVecDeque};
use relm4::prelude::*;
use relm4::{adw, gtk, Controller};
use wedroid_images::{ImageEntry, ImportedPackage};
use wedroid_vm::qemu::{default_runtime_dir, DisplayMode};
use wedroid_vm::{DeviceConfig, DeviceStore, GpuProfile, VmHandle};

use crate::dialogs::new_device::{NewDeviceDialog, NewDeviceDialogOutput};

/// One device row in the list.
pub struct DeviceRow {
    config: DeviceConfig,
    running: bool,
    index: DynamicIndex,
}

#[derive(Debug)]
pub enum DeviceRowMsg {
    Toggle,
    SetRunning(bool),
}

#[derive(Debug)]
pub enum DeviceRowOutput {
    Play(DynamicIndex),
    Stop(DynamicIndex),
    Delete(DynamicIndex),
}

#[relm4::factory(pub)]
impl FactoryComponent for DeviceRow {
    type Init = DeviceConfig;
    type Input = DeviceRowMsg;
    type Output = DeviceRowOutput;
    type CommandOutput = ();
    type ParentWidget = gtk::ListBox;

    view! {
        adw::ActionRow {
            set_title: &self.config.name,
            set_subtitle: &format!(
                "x86_64 · KVM · {} vCPU · {} MiB · {} · adb :{}",
                self.config.cpus,
                self.config.ram_mib,
                match self.config.gpu {
                    GpuProfile::Gaming => "gfxstream",
                    GpuProfile::Venus => "VirGL + Venus",
                    GpuProfile::Compatibility => "VirGL",
                    GpuProfile::Software => "2D",
                },
                self.config.adb_port,
            ),

            add_suffix = &gtk::Button {
                set_valign: gtk::Align::Center,
                set_icon_name: "user-trash-symbolic",
                set_tooltip_text: Some("Remove device"),
                add_css_class: "flat",
                connect_clicked[sender, index] => move |_| {
                    let _ = sender.output(DeviceRowOutput::Delete(index.clone()));
                },
            },

            add_suffix = &gtk::Button {
                set_valign: gtk::Align::Center,
                #[watch]
                set_icon_name: if self.running {
                    "media-playback-stop-symbolic"
                } else {
                    "media-playback-start-symbolic"
                },
                #[watch]
                set_tooltip_text: Some(if self.running { "Stop" } else { "Start" }),
                add_css_class: "flat",
                connect_clicked => DeviceRowMsg::Toggle,
            },
        }
    }

    fn init_model(config: Self::Init, index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self {
            config,
            running: false,
            index: index.clone(),
        }
    }

    fn update(&mut self, msg: Self::Input, sender: FactorySender<Self>) {
        match msg {
            DeviceRowMsg::Toggle => {
                let out = if self.running {
                    DeviceRowOutput::Stop(self.index.clone())
                } else {
                    DeviceRowOutput::Play(self.index.clone())
                };
                let _ = sender.output(out);
            }
            DeviceRowMsg::SetRunning(running) => self.running = running,
        }
    }
}

struct RunningDevice {
    vm: VmHandle,
    boot_check: tokio::task::JoinHandle<()>,
}

impl Drop for RunningDevice {
    fn drop(&mut self) {
        self.boot_check.abort();
    }
}

/// "Devices" page: listing, creation and VM lifecycle.
pub struct DevicesPage {
    store: Option<DeviceStore>,
    rows: FactoryVecDeque<DeviceRow>,
    running: HashMap<String, RunningDevice>,
    starting: HashSet<String>,
    new_dialog: Controller<NewDeviceDialog>,
    root_box: gtk::Box,
}

#[derive(Debug)]
pub enum DevicesPageMsg {
    ShowNewDialog,
    Created(
        Box<DeviceConfig>,
        Option<Box<ImageEntry>>,
        Option<ImportedPackage>,
    ),
    Play(DynamicIndex),
    Stop(DynamicIndex),
    Delete(DynamicIndex),
    VmStarted(Box<DeviceConfig>, Result<VmHandle, wedroid_vm::VmError>),
    CheckProcess(String, u32),
    VmStopped(String),
    BootResult(String, u32, Result<(), wedroid_adb::AdbError>),
    DownloadFinished(String, Result<(), String>),
}

#[derive(Debug)]
pub enum DevicesPageOutput {
    Toast(String),
    GameStarted {
        device: String,
        qmp_socket: std::path::PathBuf,
    },
}

#[relm4::component(pub)]
impl SimpleComponent for DevicesPage {
    type Init = ();
    type Input = DevicesPageMsg;
    type Output = DevicesPageOutput;

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,

            gtk::Stack {
                set_vexpand: true,

                add_named[Some("empty")] = &adw::StatusPage {
                    set_icon_name: Some("computer-symbolic"),
                    set_title: "No devices",
                    set_description: Some(
                        "Create an Android virtual device to start playing.",
                    ),
                    #[wrap(Some)]
                    set_child = &gtk::Button {
                        set_label: "Create Device",
                        set_halign: gtk::Align::Center,
                        add_css_class: "suggested-action",
                        add_css_class: "pill",
                        connect_clicked => DevicesPageMsg::ShowNewDialog,
                    },
                },

                add_named[Some("list")] = &gtk::ScrolledWindow {
                    #[wrap(Some)]
                    set_child = &adw::Clamp {
                        set_maximum_size: 640,
                        set_margin_all: 24,

                        #[wrap(Some)]
                        set_child = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 18,

                            #[local_ref]
                            device_list -> gtk::ListBox {
                                add_css_class: "boxed-list",
                                set_selection_mode: gtk::SelectionMode::None,
                            },

                            gtk::Button {
                                set_label: "New Device",
                                set_halign: gtk::Align::Center,
                                add_css_class: "pill",
                                connect_clicked => DevicesPageMsg::ShowNewDialog,
                            },
                        },
                    },
                },
                #[watch]
                set_visible_child_name: if model.rows.is_empty() { "empty" } else { "list" },
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let rows = FactoryVecDeque::<DeviceRow>::builder()
            .launch(gtk::ListBox::default())
            .forward(sender.input_sender(), |out| match out {
                DeviceRowOutput::Play(i) => DevicesPageMsg::Play(i),
                DeviceRowOutput::Stop(i) => DevicesPageMsg::Stop(i),
                DeviceRowOutput::Delete(i) => DevicesPageMsg::Delete(i),
            });

        let new_dialog =
            NewDeviceDialog::builder()
                .launch(())
                .forward(sender.input_sender(), |out| match out {
                    NewDeviceDialogOutput::Created(cfg, entry, package) => {
                        DevicesPageMsg::Created(cfg, entry, package)
                    }
                });

        let store = match DeviceStore::default_location() {
            Ok(store) => Some(store),
            Err(e) => {
                tracing::error!("device storage unavailable: {e}");
                None
            }
        };

        let mut model = DevicesPage {
            store,
            rows,
            running: HashMap::new(),
            starting: HashSet::new(),
            new_dialog,
            root_box: root.clone(),
        };

        if let Some(store) = &model.store {
            match store.list() {
                Ok(devices) => {
                    let mut guard = model.rows.guard();
                    for device in devices {
                        guard.push_back(device);
                    }
                }
                Err(e) => tracing::error!("failed to list devices: {e}"),
            }
        }

        let device_list = model.rows.widget().clone();
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            DevicesPageMsg::ShowNewDialog => {
                self.new_dialog.widget().present(Some(&self.root_box));
            }
            DevicesPageMsg::Created(cfg, entry, package) => {
                let cfg = *cfg;
                let entry = entry.map(|entry| *entry);
                let Some(store) = &self.store else {
                    self.toast(&sender, "Device storage is unavailable".into());
                    return;
                };
                if cfg.slug().is_empty()
                    || store.dir().join(format!("{}.json", cfg.slug())).exists()
                {
                    self.toast(
                        &sender,
                        "Choose a unique device name containing letters or numbers".into(),
                    );
                    return;
                }
                if let Err(e) = store.save(&cfg) {
                    self.toast(&sender, format!("Failed to save device: {e}"));
                    return;
                }
                if let Some(package) = package {
                    package.keep();
                }
                self.toast(&sender, format!("Device \"{}\" created", cfg.name));

                if let Some(entry) = entry {
                    if !cfg.image.exists() {
                        self.toast(
                            &sender,
                            format!(
                                "Downloading {} image ({} MiB)...",
                                entry.name,
                                entry.size_bytes >> 20
                            ),
                        );
                        let input = sender.input_sender().clone();
                        let name = cfg.name.clone();
                        let download_dest = cfg.image.clone();
                        let entry_for_image = entry.clone();
                        relm4::spawn(async move {
                            let result = wedroid_images::download_image(
                                &entry_for_image,
                                &download_dest,
                                |_| {},
                            )
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string());
                            input.emit(DevicesPageMsg::DownloadFinished(
                                format!("{name} image"),
                                result,
                            ));
                        });
                    }
                }
                self.rows.guard().push_back(cfg);
            }
            DevicesPageMsg::DownloadFinished(name, result) => match result {
                Ok(()) => self.toast(&sender, format!("Image for \"{name}\" is ready")),
                Err(e) => self.toast(&sender, format!("Download for \"{name}\" failed: {e}")),
            },
            DevicesPageMsg::Play(index) => self.play(index, &sender),
            DevicesPageMsg::VmStarted(cfg, result) => {
                self.starting.remove(&cfg.name);
                if !self.rows.iter().any(|row| row.config == *cfg) {
                    return;
                }
                match result {
                    Ok(handle) => {
                        let qmp_socket = handle.qmp_socket.clone();
                        let pid = handle.child.id();
                        let input = sender.input_sender().clone();
                        let name = cfg.name.clone();
                        let adb = wedroid_adb::AdbClient::for_local_port(cfg.adb_port);
                        let boot_check = relm4::spawn(async move {
                            let result = adb.wait_for_boot(Duration::from_secs(120)).await;
                            let _ = input.send(DevicesPageMsg::BootResult(name, pid, result));
                        });
                        self.running.insert(
                            cfg.name.clone(),
                            RunningDevice {
                                vm: handle,
                                boot_check,
                            },
                        );
                        self.set_running_by_name(&cfg.name, true);
                        sender.input(DevicesPageMsg::CheckProcess(cfg.name.clone(), pid));
                        let _ = sender.output(DevicesPageOutput::GameStarted {
                            device: cfg.name.clone(),
                            qmp_socket,
                        });
                    }
                    Err(e) => self.toast(&sender, format!("Failed to start \"{}\": {e}", cfg.name)),
                }
            }
            DevicesPageMsg::CheckProcess(name, pid) => {
                let Some(RunningDevice { vm, .. }) = self.running.get_mut(&name) else {
                    return;
                };
                if vm.child.id() != pid {
                    return;
                }
                if vm.is_running() {
                    let input = sender.input_sender().clone();
                    relm4::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let _ = input.send(DevicesPageMsg::CheckProcess(name, pid));
                    });
                } else {
                    self.running.remove(&name);
                    self.set_running_by_name(&name, false);
                    self.toast(&sender, format!("QEMU exited for \"{name}\""));
                }
            }
            DevicesPageMsg::Stop(index) => self.stop(index, &sender),
            DevicesPageMsg::Delete(index) => {
                let i = index.current_index();
                let removed = self.rows.guard().remove(i);
                if let Some(row) = removed {
                    self.running.remove(&row.config.name);
                    if let Some(store) = &self.store {
                        let _ = store.remove(&row.config);
                    }
                    self.toast(&sender, format!("\"{}\" removed", row.config.name));
                }
            }
            DevicesPageMsg::VmStopped(name) => {
                self.running.remove(&name);
                self.set_running_by_name(&name, false);
                self.toast(&sender, format!("\"{name}\" stopped"));
            }
            DevicesPageMsg::BootResult(name, pid, result) => {
                let Some(device) = self.running.get_mut(&name) else {
                    return;
                };
                if device.vm.child.id() != pid || !device.vm.is_running() {
                    return;
                }
                let message = match result {
                    Ok(()) => format!("Android finished starting on “{name}”"),
                    Err(wedroid_adb::AdbError::Timeout) => {
                        format!(
                            "ADB could not confirm Android startup on “{name}” within two minutes"
                        )
                    }
                    Err(e) => format!("Could not check Android startup on “{name}”: {e}"),
                };
                self.toast(&sender, message);
            }
        }
    }
}

impl DevicesPage {
    fn toast(&self, sender: &ComponentSender<Self>, text: String) {
        let _ = sender.output(DevicesPageOutput::Toast(text));
    }

    fn set_running_by_name(&mut self, name: &str, running: bool) {
        let guard = self.rows.guard();
        for i in 0..guard.len() {
            if guard.get(i).is_some_and(|r| r.config.name == name) {
                guard.send(i, DeviceRowMsg::SetRunning(running));
            }
        }
    }

    fn play(&mut self, index: DynamicIndex, sender: &ComponentSender<Self>) {
        let Some(cfg) = self
            .rows
            .get(index.current_index())
            .map(|r| r.config.clone())
        else {
            return;
        };
        if self.running.contains_key(&cfg.name) || self.starting.contains(&cfg.name) {
            return;
        }
        if !cfg.image.exists() {
            self.toast(
                sender,
                format!("The disk for \"{}\" is unavailable", cfg.name),
            );
            return;
        }
        let runtime_dir = default_runtime_dir();
        self.starting.insert(cfg.name.clone());
        let display = gtk::prelude::WidgetExt::display(&self.root_box);
        let gl = display.backend().is_wayland() && display.dmabuf_formats().n_formats() > 0;
        if !gl && cfg.gpu != GpuProfile::Software {
            self.toast(
                sender,
                "Using 2D graphics because DMA-BUF is unavailable".into(),
            );
        } else {
            self.toast(sender, format!("Starting \"{}\"…", cfg.name));
        }
        let input = sender.input_sender().clone();
        relm4::spawn_blocking(move || {
            let result = VmHandle::spawn(&cfg, DisplayMode::Dbus { gl }, &runtime_dir);
            let _ = input.send(DevicesPageMsg::VmStarted(Box::new(cfg), result));
        });
    }

    fn stop(&mut self, index: DynamicIndex, sender: &ComponentSender<Self>) {
        let Some(name) = self
            .rows
            .get(index.current_index())
            .map(|r| r.config.name.clone())
        else {
            return;
        };
        let Some(mut device) = self.running.remove(&name) else {
            self.set_running_by_name(&name, false);
            return;
        };
        device.boot_check.abort();
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let stopped = tokio::time::timeout(Duration::from_secs(10), async {
                let _ = device.vm.shutdown().await;
                while device.vm.is_running() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await;
            if stopped.is_err() {
                device.vm.kill();
            }
            input.emit(DevicesPageMsg::VmStopped(name));
        });
    }
}
