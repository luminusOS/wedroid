use std::collections::HashMap;
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::factory::{DynamicIndex, FactoryComponent, FactorySender, FactoryVecDeque};
use relm4::prelude::*;
use relm4::{adw, gtk, Controller};
use wedroid_vm::qemu::{default_runtime_dir, DisplayMode};
use wedroid_vm::{DeviceConfig, DeviceStore, GpuProfile, VmHandle};

use crate::dialogs::new_device::{NewDeviceDialog, NewDeviceDialogOutput};

/// Linha de um dispositivo na lista.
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
                "{} vCPU · {} MiB · {} · adb :{}",
                self.config.cpus,
                self.config.ram_mib,
                match self.config.gpu {
                    GpuProfile::Gaming => "gfxstream",
                    GpuProfile::Compatibility => "VirGL/Venus",
                },
                self.config.adb_port,
            ),

            add_suffix = &gtk::Button {
                set_valign: gtk::Align::Center,
                set_icon_name: "user-trash-symbolic",
                set_tooltip_text: Some("Remover dispositivo"),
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
                set_tooltip_text: Some(if self.running { "Parar" } else { "Iniciar" }),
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

/// Página "Dispositivos": lista, criação e ciclo de vida das VMs.
pub struct DevicesPage {
    store: Option<DeviceStore>,
    rows: FactoryVecDeque<DeviceRow>,
    running: HashMap<String, VmHandle>,
    new_dialog: Controller<NewDeviceDialog>,
    root_box: gtk::Box,
}

#[derive(Debug)]
pub enum DevicesPageMsg {
    ShowNewDialog,
    Created(DeviceConfig),
    Play(DynamicIndex),
    Stop(DynamicIndex),
    Delete(DynamicIndex),
    VmStopped(String),
    AdbResult(String, Result<(), String>),
}

#[derive(Debug)]
pub enum DevicesPageOutput {
    Toast(String),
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
                #[watch]
                set_visible_child_name: if model.rows.is_empty() { "empty" } else { "list" },

                add_named[Some("empty")] = &adw::StatusPage {
                    set_icon_name: Some("computer-symbolic"),
                    set_title: "Nenhum dispositivo",
                    set_description: Some(
                        "Crie um dispositivo virtual Android para começar a jogar.",
                    ),
                    #[wrap(Some)]
                    set_child = &gtk::Button {
                        set_label: "Criar dispositivo",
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
                                set_label: "Novo dispositivo",
                                set_halign: gtk::Align::Center,
                                add_css_class: "pill",
                                connect_clicked => DevicesPageMsg::ShowNewDialog,
                            },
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
                    NewDeviceDialogOutput::Created(cfg) => DevicesPageMsg::Created(cfg),
                });

        let store = match DeviceStore::default_location() {
            Ok(store) => Some(store),
            Err(e) => {
                tracing::error!("sem armazenamento de dispositivos: {e}");
                None
            }
        };

        let mut model = DevicesPage {
            store,
            rows,
            running: HashMap::new(),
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
                Err(e) => tracing::error!("falha ao listar dispositivos: {e}"),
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
            DevicesPageMsg::Created(cfg) => {
                if let Some(store) = &self.store {
                    if let Err(e) = store.save(&cfg) {
                        self.toast(&sender, format!("Erro ao salvar dispositivo: {e}"));
                        return;
                    }
                }
                self.toast(&sender, format!("Dispositivo \"{}\" criado", cfg.name));
                self.rows.guard().push_back(cfg);
            }
            DevicesPageMsg::Play(index) => self.play(index, &sender),
            DevicesPageMsg::Stop(index) => self.stop(index, &sender),
            DevicesPageMsg::Delete(index) => {
                let i = index.current_index();
                let removed = self.rows.guard().remove(i);
                if let Some(row) = removed {
                    if let Some(mut handle) = self.running.remove(&row.config.name) {
                        handle.kill();
                    }
                    if let Some(store) = &self.store {
                        let _ = store.remove(&row.config);
                    }
                    self.toast(&sender, format!("\"{}\" removido", row.config.name));
                }
            }
            DevicesPageMsg::VmStopped(name) => {
                self.running.remove(&name);
                self.set_running_by_name(&name, false);
                self.toast(&sender, format!("\"{name}\" parado"));
            }
            DevicesPageMsg::AdbResult(name, result) => match result {
                Ok(()) => self.toast(&sender, format!("ADB conectado a \"{name}\"")),
                Err(e) => tracing::warn!("ADB não conectou a {name}: {e}"),
            },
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
        if self.running.contains_key(&cfg.name) {
            return;
        }
        // Display GTK do QEMU é provisório até os bindings do libmks
        // (Fase 0) permitirem embutir MksDisplay na janela.
        match VmHandle::spawn(
            &cfg,
            DisplayMode::Gtk,
            &default_runtime_dir(),
            "qemu-system-x86_64",
        ) {
            Ok(handle) => {
                self.running.insert(cfg.name.clone(), handle);
                self.set_running_by_name(&cfg.name, true);
                self.toast(sender, format!("\"{}\" iniciando…", cfg.name));

                let input = sender.input_sender().clone();
                let name = cfg.name.clone();
                let port = cfg.adb_port;
                relm4::spawn(async move {
                    let adb = wedroid_adb::AdbClient::for_local_port(port);
                    let result = adb
                        .connect(Duration::from_secs(90))
                        .await
                        .map_err(|e| e.to_string());
                    input.emit(DevicesPageMsg::AdbResult(name, result));
                });
            }
            Err(e) => self.toast(sender, format!("Falha ao iniciar \"{}\": {e}", cfg.name)),
        }
    }

    fn stop(&mut self, index: DynamicIndex, sender: &ComponentSender<Self>) {
        let Some(name) = self
            .rows
            .get(index.current_index())
            .map(|r| r.config.name.clone())
        else {
            return;
        };
        let Some(mut handle) = self.running.remove(&name) else {
            self.set_running_by_name(&name, false);
            return;
        };
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let _ = handle.shutdown().await;
            // Tempo para o Android desligar; depois força.
            tokio::time::sleep(Duration::from_secs(10)).await;
            handle.kill();
            input.emit(DevicesPageMsg::VmStopped(name));
        });
    }
}
