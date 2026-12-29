use std::path::{Path, PathBuf};
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk};
use wedroid_images::{Arch, ImageEntry, ImageKind};
use wedroid_vm::qemu::{default_runtime_dir, DisplayMode};
use wedroid_vm::{BootProfile, DeviceConfig, GpuProfile, VmHandle};

const DOWNLOAD_AND_PLAY: &str = "Download & Play";
const PLAY: &str = "Play";
const SHOW_GAME: &str = "Show Game";
const STOP: &str = "Stop";

#[derive(Debug, Clone, PartialEq, Eq)]
enum ImagePhase {
    NotDownloaded,
    Downloading { received: u64, total: Option<u64> },
    Extracting,
    Ready,
    Starting,
    Running,
    Stopping,
    Failed(String),
}

impl ImagePhase {
    fn is_vm_busy(&self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopping)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrimaryAction {
    DownloadAndPlay,
    Play,
    ShowGame,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PrimarySpec {
    label: String,
    sensitive: bool,
    action: PrimaryAction,
}

fn download_percent(entry: &ImageEntry, received: u64, total: Option<u64>) -> u8 {
    let total = total.filter(|total| *total > 0).unwrap_or(entry.size_bytes);
    if total == 0 {
        return 0;
    }
    ((received.min(total) as f64 / total as f64) * 100.0).round() as u8
}

fn primary_spec(
    phase: &ImagePhase,
    entry: &ImageEntry,
    ready: bool,
    other_busy: bool,
) -> PrimarySpec {
    let spec = |label: &str, sensitive: bool, action: PrimaryAction| PrimarySpec {
        label: label.to_string(),
        sensitive,
        action,
    };
    match phase {
        ImagePhase::Downloading { received, total } => spec(
            &format!(
                "Downloading… {}%",
                download_percent(entry, *received, *total)
            ),
            false,
            PrimaryAction::None,
        ),
        ImagePhase::Extracting => spec("Extracting…", false, PrimaryAction::None),
        ImagePhase::Starting => spec("Starting…", false, PrimaryAction::None),
        ImagePhase::Stopping => spec("Stopping…", false, PrimaryAction::None),
        ImagePhase::Running => spec(SHOW_GAME, true, PrimaryAction::ShowGame),
        _ if other_busy => spec("Another image is running", false, PrimaryAction::None),
        ImagePhase::NotDownloaded => spec(DOWNLOAD_AND_PLAY, true, PrimaryAction::DownloadAndPlay),
        ImagePhase::Ready => spec(PLAY, true, PrimaryAction::Play),
        ImagePhase::Failed(_) if ready => spec(PLAY, true, PrimaryAction::Play),
        ImagePhase::Failed(_) => spec("Retry Download", true, PrimaryAction::DownloadAndPlay),
    }
}

fn human_size(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes >= GIB as u64 {
        format!("{:.1} GiB", bytes as f64 / GIB)
    } else {
        format!("{:.0} MiB", (bytes as f64 / MIB).max(1.0))
    }
}

fn row_status(phase: &ImagePhase, entry: &ImageEntry) -> String {
    match phase {
        ImagePhase::NotDownloaded => "Not downloaded".into(),
        ImagePhase::Downloading { received, total } => {
            format!(
                "Downloading {}%",
                download_percent(entry, *received, *total)
            )
        }
        ImagePhase::Extracting => "Extracting…".into(),
        ImagePhase::Ready => "Ready".into(),
        ImagePhase::Starting => "Starting…".into(),
        ImagePhase::Running => "Running".into(),
        ImagePhase::Stopping => "Stopping…".into(),
        ImagePhase::Failed(_) => "Error".into(),
    }
}

fn selected_status(entry: &ImageEntry, phase: &ImagePhase) -> String {
    match phase {
        ImagePhase::NotDownloaded => {
            format!("{} · {} download", entry.name, human_size(entry.size_bytes))
        }
        ImagePhase::Downloading { received, total } => {
            let total = total.filter(|total| *total > 0).unwrap_or(entry.size_bytes);
            format!(
                "Downloading {}: {} of {} ({}%)",
                entry.name,
                human_size(*received),
                human_size(total),
                download_percent(entry, *received, Some(total))
            )
        }
        ImagePhase::Extracting => format!("Extracting {}…", entry.name),
        ImagePhase::Ready => format!("{} is ready to play.", entry.name),
        ImagePhase::Starting => format!("Starting {}…", entry.name),
        ImagePhase::Running => format!("{} is running.", entry.name),
        ImagePhase::Stopping => format!("Stopping {}…", entry.name),
        ImagePhase::Failed(error) => error.clone(),
    }
}

fn image_ready(path: &Path, entry: &ImageEntry) -> bool {
    match entry.kind {
        ImageKind::Disk => match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() => entry.size_bytes == 0 || meta.len() == entry.size_bytes,
            _ => false,
        },
        ImageKind::Package => [
            "manifest.json",
            "cmdline",
            "kernel",
            "initrd",
            "SHA256SUMS",
            "super_disk.qcow2",
        ]
        .iter()
        .all(|name| path.join(name).is_file()),
    }
}

fn device_config(entry: &ImageEntry, target: &Path) -> Result<DeviceConfig, String> {
    let mut cfg = DeviceConfig::new(entry.name.clone(), target);
    cfg.arm_translation = entry.arm_translation.is_some();
    if entry.kind == ImageKind::Package {
        let info = wedroid_images::package_info(target).map_err(|error| error.to_string())?;
        cfg.image = info.disk();
        cfg.boot = BootProfile::X86_64 {
            cmdline: info.cmdline,
            nvme: info.nvme,
        };
        cfg.optimize_for_gaming();
    }
    Ok(cfg)
}

fn entry_target(images_dir: &Path, entry: &ImageEntry) -> PathBuf {
    match entry.kind {
        ImageKind::Disk => images_dir.join(entry.file_name()),
        ImageKind::Package => images_dir.join(&entry.id),
    }
}

fn download_target(images_dir: &Path, entry: &ImageEntry) -> PathBuf {
    images_dir.join(entry.file_name())
}

fn default_images_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("wedroid")
        .join("images")
}

struct ImageRowWidgets {
    action: adw::ActionRow,
    check: gtk::CheckButton,
    progress: gtk::ProgressBar,
    status: gtk::Label,
}

impl ImageRowWidgets {
    fn new(
        index: usize,
        entry: &ImageEntry,
        selected: bool,
        group: Option<&gtk::CheckButton>,
        input: &relm4::Sender<ImagesPageMsg>,
    ) -> Self {
        let action = adw::ActionRow::builder()
            .title(entry.name.clone())
            .subtitle(format!(
                "{} · x86_64 · {}",
                entry.android_version,
                human_size(entry.size_bytes)
            ))
            .activatable(true)
            .build();

        let check = gtk::CheckButton::new();
        check.set_valign(gtk::Align::Center);
        check.set_tooltip_text(Some(&format!("Select {}", entry.name)));
        check.set_active(selected);
        if let Some(group) = group {
            check.set_group(Some(group));
        }
        {
            let input = input.clone();
            check.connect_toggled(move |button| {
                if button.is_active() {
                    input.emit(ImagesPageMsg::Select(index));
                }
            });
        }
        action.add_prefix(&check);

        let progress = gtk::ProgressBar::new();
        progress.set_size_request(120, -1);
        progress.set_valign(gtk::Align::Center);
        progress.set_visible(false);

        let status = gtk::Label::new(None);
        status.add_css_class("dim-label");
        status.add_css_class("caption");

        let suffix = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        suffix.set_valign(gtk::Align::Center);
        suffix.append(&progress);
        suffix.append(&status);
        action.add_suffix(&suffix);

        {
            let input = input.clone();
            action.connect_activated(move |_| {
                input.emit(ImagesPageMsg::Select(index));
            });
        }

        Self {
            action,
            check,
            progress,
            status,
        }
    }

    fn render(&self, entry: &ImageEntry, phase: &ImagePhase, selected: bool) {
        self.check.set_active(selected);
        self.status.set_label(&row_status(phase, entry));
        match phase {
            ImagePhase::Downloading { received, total } => {
                let fraction = download_percent(entry, *received, *total) as f64 / 100.0;
                self.progress.set_fraction(fraction);
                self.progress.set_visible(true);
            }
            _ => self.progress.set_visible(false),
        }
    }
}

struct RunningImage {
    id: String,
    vm: Option<VmHandle>,
    boot_check: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for RunningImage {
    fn drop(&mut self) {
        if let Some(boot_check) = self.boot_check.take() {
            boot_check.abort();
        }
    }
}

/// Image picker shown as the app's home. Images are downloaded and launched
/// without creating a persistent device configuration first.
pub struct ImagesPage {
    entries: Vec<ImageEntry>,
    images_dir: PathBuf,
    paths: Vec<PathBuf>,
    states: Vec<ImagePhase>,
    rows: Vec<ImageRowWidgets>,
    selected: usize,
    running: Option<RunningImage>,
    status_label: gtk::Label,
    primary_button: gtk::Button,
    stop_button: gtk::Button,
    bottom_bar: gtk::Box,
    root_box: gtk::Box,
}

#[derive(Debug)]
pub enum ImagesPageMsg {
    Select(usize),
    Primary,
    Stop,
    DownloadProgress(String, u64, Option<u64>),
    DownloadFinished(String, Result<PathBuf, String>),
    ExtractFinished(String, Result<(), String>),
    VmStarted(
        String,
        Box<DeviceConfig>,
        Result<VmHandle, wedroid_vm::VmError>,
    ),
    CheckProcess(String, u32),
    VmStopped(String),
    BootResult(String, u32, Result<(), wedroid_adb::AdbError>),
}

#[derive(Debug)]
pub enum ImagesPageOutput {
    Toast(String),
    OpenGame { device: String, qmp_socket: PathBuf },
    ShowGame { device: String, qmp_socket: PathBuf },
    GameStopped,
}

#[relm4::component(pub)]
impl SimpleComponent for ImagesPage {
    type Init = ();
    type Input = ImagesPageMsg;
    type Output = ImagesPageOutput;

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,

            gtk::Stack {
                set_vexpand: true,

                add_named[Some("empty")] = &adw::StatusPage {
                    set_icon_name: Some("folder-download-symbolic"),
                    set_title: "No images available",
                    set_description: Some("No Android images are available to download right now."),
                },

                add_named[Some("list")] = &gtk::ScrolledWindow {
                    set_policy: (gtk::PolicyType::Never, gtk::PolicyType::Automatic),
                    #[wrap(Some)]
                    set_child = &adw::Clamp {
                        set_maximum_size: 680,
                        set_margin_top: 18,
                        set_margin_bottom: 18,
                        set_margin_start: 24,
                        set_margin_end: 24,
                        #[wrap(Some)]
                        set_child = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 12,
                            gtk::Label {
                                set_label: "Choose an image to download and play.",
                                set_halign: gtk::Align::Start,
                                add_css_class: "title-4",
                            },
                            #[local_ref]
                            list_box -> gtk::ListBox {
                                add_css_class: "boxed-list",
                                set_selection_mode: gtk::SelectionMode::None,
                            },
                        },
                    },
                },
                #[watch]
                set_visible_child_name: if model.entries.is_empty() { "empty" } else { "list" },
            },

            #[local_ref]
            bottom_bar -> gtk::Box {
                set_orientation: gtk::Orientation::Vertical,
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let mut entries = wedroid_images::builtin_catalog().unwrap_or_else(|error| {
            tracing::error!("invalid image catalog: {error}");
            Vec::new()
        });
        entries.retain(|entry| entry.arch == Arch::X86_64);

        let images_dir = default_images_dir();
        let paths: Vec<PathBuf> = entries
            .iter()
            .map(|entry| entry_target(&images_dir, entry))
            .collect();
        let states: Vec<ImagePhase> = entries
            .iter()
            .zip(&paths)
            .map(|(entry, path)| {
                if image_ready(path, entry) {
                    ImagePhase::Ready
                } else {
                    ImagePhase::NotDownloaded
                }
            })
            .collect();
        let selected = states
            .iter()
            .position(|state| *state == ImagePhase::Ready)
            .unwrap_or(0);

        let list_box = gtk::ListBox::new();
        list_box.add_css_class("boxed-list");
        list_box.set_selection_mode(gtk::SelectionMode::None);

        let mut rows = Vec::with_capacity(entries.len());
        let mut group: Option<gtk::CheckButton> = None;
        for (index, entry) in entries.iter().enumerate() {
            let row = ImageRowWidgets::new(
                index,
                entry,
                index == selected,
                group.as_ref(),
                sender.input_sender(),
            );
            if group.is_none() {
                group = Some(row.check.clone());
            }
            list_box.append(&row.action);
            rows.push(row);
        }

        let status_label = gtk::Label::new(None);
        status_label.set_hexpand(true);
        status_label.set_xalign(0.0);
        status_label.set_wrap(true);
        status_label.set_valign(gtk::Align::Center);
        status_label.add_css_class("dim-label");

        let stop_button = gtk::Button::with_label(STOP);
        stop_button.set_valign(gtk::Align::Center);
        stop_button.add_css_class("destructive-action");
        stop_button.add_css_class("pill");

        let primary_button = gtk::Button::new();
        primary_button.set_valign(gtk::Align::Center);
        primary_button.add_css_class("suggested-action");
        primary_button.add_css_class("pill");

        let bottom_bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        bottom_bar.append(&separator);
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        controls.set_margin_top(12);
        controls.set_margin_bottom(12);
        controls.set_margin_start(18);
        controls.set_margin_end(18);
        controls.append(&status_label);
        controls.append(&stop_button);
        controls.append(&primary_button);
        bottom_bar.append(&controls);

        {
            let input = sender.input_sender().clone();
            primary_button.connect_clicked(move |_| {
                input.emit(ImagesPageMsg::Primary);
            });
        }
        {
            let input = sender.input_sender().clone();
            stop_button.connect_clicked(move |_| {
                input.emit(ImagesPageMsg::Stop);
            });
        }

        let mut model = Self {
            entries,
            images_dir,
            paths,
            states,
            rows,
            selected,
            running: None,
            status_label,
            primary_button,
            stop_button,
            bottom_bar,
            root_box: root.clone(),
        };
        model.refresh();

        let bottom_bar = model.bottom_bar.clone();
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            ImagesPageMsg::Select(index) => {
                if index < self.entries.len() && self.selected != index {
                    self.selected = index;
                    self.refresh();
                }
            }
            ImagesPageMsg::Primary => self.primary(&sender),
            ImagesPageMsg::Stop => self.stop(&sender),
            ImagesPageMsg::DownloadProgress(id, received, total) => {
                if let Some(index) = self.index_of(&id) {
                    if matches!(self.states[index], ImagePhase::Downloading { .. }) {
                        self.states[index] = ImagePhase::Downloading { received, total };
                        self.refresh();
                    }
                }
            }
            ImagesPageMsg::DownloadFinished(id, result) => {
                let Some(index) = self.index_of(&id) else {
                    return;
                };
                match result {
                    Ok(_) if self.entries[index].kind == ImageKind::Disk => {
                        self.finish_ready(index, &sender);
                    }
                    Ok(archive) => {
                        self.states[index] = ImagePhase::Extracting;
                        self.refresh();
                        self.toast(&sender, format!("Extracting {}…", self.entries[index].name));
                        let images_dir = self.images_dir.clone();
                        let input = sender.input_sender().clone();
                        relm4::spawn_blocking(move || {
                            let result =
                                wedroid_images::install_package_archive(&archive, &images_dir, &id)
                                    .map(|_| ())
                                    .map_err(|error| error.to_string());
                            let _ = std::fs::remove_file(&archive);
                            input.emit(ImagesPageMsg::ExtractFinished(id, result));
                        });
                    }
                    Err(error) => {
                        self.states[index] = ImagePhase::Failed(error.clone());
                        self.refresh();
                        self.toast(&sender, format!("Download failed: {error}"));
                    }
                }
            }
            ImagesPageMsg::ExtractFinished(id, result) => {
                let Some(index) = self.index_of(&id) else {
                    return;
                };
                match result {
                    Ok(()) => self.finish_ready(index, &sender),
                    Err(error) => {
                        self.states[index] = ImagePhase::Failed(error.clone());
                        self.refresh();
                        self.toast(&sender, format!("Extraction failed: {error}"));
                    }
                }
            }
            ImagesPageMsg::VmStarted(id, cfg, result) => {
                let Some(index) = self.index_of(&id) else {
                    if let Ok(mut handle) = result {
                        handle.kill();
                    }
                    return;
                };
                match result {
                    Ok(handle) => {
                        let qmp_socket = handle.qmp_socket.clone();
                        let pid = handle.child.id();
                        let input = sender.input_sender().clone();
                        let name = cfg.name.clone();
                        let adb = wedroid_adb::AdbClient::for_local_port(cfg.adb_port);
                        let boot_check = relm4::spawn(async move {
                            let result = adb.wait_for_boot(Duration::from_secs(120)).await;
                            let _ = input.send(ImagesPageMsg::BootResult(name, pid, result));
                        });
                        self.running = Some(RunningImage {
                            id: id.clone(),
                            vm: Some(handle),
                            boot_check: Some(boot_check),
                        });
                        self.states[index] = ImagePhase::Running;
                        self.refresh();
                        sender.input(ImagesPageMsg::CheckProcess(id, pid));
                        let _ = sender.output(ImagesPageOutput::OpenGame {
                            device: cfg.name.clone(),
                            qmp_socket,
                        });
                    }
                    Err(error) => {
                        self.states[index] = ImagePhase::Failed(error.to_string());
                        self.refresh();
                        self.toast(
                            &sender,
                            format!("Failed to start \"{}\": {error}", cfg.name),
                        );
                    }
                }
            }
            ImagesPageMsg::CheckProcess(id, pid) => {
                let Some(running) = self.running.as_mut() else {
                    return;
                };
                if running.id != id {
                    return;
                }
                let Some(vm) = running.vm.as_mut() else {
                    return;
                };
                if vm.child.id() != pid {
                    return;
                }
                if vm.is_running() {
                    let input = sender.input_sender().clone();
                    relm4::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let _ = input.send(ImagesPageMsg::CheckProcess(id, pid));
                    });
                } else {
                    let name = self
                        .index_of(&id)
                        .map(|index| self.entries[index].name.clone())
                        .unwrap_or_else(|| id.clone());
                    self.running = None;
                    if let Some(index) = self.index_of(&id) {
                        self.states[index] = ImagePhase::Ready;
                    }
                    self.refresh();
                    self.toast(&sender, format!("QEMU exited for \"{name}\""));
                    let _ = sender.output(ImagesPageOutput::GameStopped);
                }
            }
            ImagesPageMsg::VmStopped(id) => {
                let name = self
                    .index_of(&id)
                    .map(|index| self.entries[index].name.clone())
                    .unwrap_or_else(|| id.clone());
                if let Some(index) = self.index_of(&id) {
                    if !matches!(self.states[index], ImagePhase::Failed(_)) {
                        self.states[index] = ImagePhase::Ready;
                    }
                }
                self.refresh();
                self.toast(&sender, format!("\"{name}\" stopped"));
                let _ = sender.output(ImagesPageOutput::GameStopped);
            }
            ImagesPageMsg::BootResult(name, pid, result) => {
                let Some(running) = self.running.as_mut() else {
                    return;
                };
                let Some(vm) = running.vm.as_mut() else {
                    return;
                };
                if vm.child.id() != pid || !vm.is_running() {
                    return;
                }
                let message = match result {
                    Ok(()) => format!("Android finished starting on “{name}”"),
                    Err(wedroid_adb::AdbError::Timeout) => {
                        format!(
                            "ADB could not confirm Android startup on “{name}” within two minutes"
                        )
                    }
                    Err(error) => format!("Could not check Android startup on “{name}”: {error}"),
                };
                self.toast(&sender, message);
            }
        }
    }
}

impl ImagesPage {
    fn index_of(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    fn toast(&self, sender: &ComponentSender<Self>, text: String) {
        let _ = sender.output(ImagesPageOutput::Toast(text));
    }

    fn finish_ready(&mut self, index: usize, sender: &ComponentSender<Self>) {
        self.states[index] = ImagePhase::Ready;
        self.refresh();
        let should_play = index == self.selected && self.running.is_none();
        if should_play {
            self.toast(
                sender,
                format!("{} is ready. Starting…", self.entries[index].name),
            );
            self.play(index, sender);
        } else {
            self.toast(
                sender,
                format!("{} is ready to play", self.entries[index].name),
            );
        }
    }

    fn refresh(&mut self) {
        let has_entries = !self.entries.is_empty();
        self.bottom_bar.set_visible(has_entries);
        if !has_entries {
            return;
        }
        self.selected = self.selected.min(self.entries.len() - 1);
        for index in 0..self.entries.len() {
            self.rows[index].render(
                &self.entries[index],
                &self.states[index],
                index == self.selected,
            );
        }

        let entry = &self.entries[self.selected];
        let phase = &self.states[self.selected];
        let ready = image_ready(&self.paths[self.selected], entry);
        let other_busy = self
            .states
            .iter()
            .enumerate()
            .any(|(index, state)| index != self.selected && state.is_vm_busy());
        let spec = primary_spec(phase, entry, ready, other_busy);
        self.primary_button.set_label(&spec.label);
        self.primary_button.set_sensitive(spec.sensitive);
        self.stop_button
            .set_visible(matches!(phase, ImagePhase::Running));
        self.status_label.set_label(&selected_status(entry, phase));
    }

    fn primary(&mut self, sender: &ComponentSender<Self>) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        let phase = self.states[self.selected].clone();
        let ready = image_ready(&self.paths[self.selected], &entry);
        let other_busy = self
            .states
            .iter()
            .enumerate()
            .any(|(index, state)| index != self.selected && state.is_vm_busy());
        let spec = primary_spec(&phase, &entry, ready, other_busy);
        match spec.action {
            PrimaryAction::DownloadAndPlay => self.start_download(self.selected, sender),
            PrimaryAction::Play => self.play(self.selected, sender),
            PrimaryAction::ShowGame => {
                if let Some(running) = &self.running {
                    let Some(index) = self.index_of(&running.id) else {
                        return;
                    };
                    let Some(vm) = running.vm.as_ref() else {
                        return;
                    };
                    let _ = sender.output(ImagesPageOutput::ShowGame {
                        device: self.entries[index].name.clone(),
                        qmp_socket: vm.qmp_socket.clone(),
                    });
                }
            }
            PrimaryAction::None => {}
        }
    }

    fn start_download(&mut self, index: usize, sender: &ComponentSender<Self>) {
        let entry = self.entries[index].clone();
        let dest = download_target(&self.images_dir, &entry);
        self.states[index] = ImagePhase::Downloading {
            received: 0,
            total: Some(entry.size_bytes),
        };
        self.refresh();
        self.toast(
            sender,
            format!(
                "Downloading {} ({})…",
                entry.name,
                human_size(entry.size_bytes)
            ),
        );

        let input = sender.input_sender().clone();
        let id = entry.id.clone();
        let total_hint = entry.size_bytes;
        relm4::spawn(async move {
            let progress_input = input.clone();
            let progress_id = id.clone();
            let mut last_percent = u8::MAX;
            let result = wedroid_images::download_image(&entry, &dest, move |(received, total)| {
                let total = total.filter(|total| *total > 0).unwrap_or(total_hint);
                let percent = if total == 0 {
                    0
                } else {
                    ((received.min(total) as f64 / total as f64) * 100.0).round() as u8
                };
                if percent != last_percent {
                    last_percent = percent;
                    progress_input.emit(ImagesPageMsg::DownloadProgress(
                        progress_id.clone(),
                        received,
                        Some(total),
                    ));
                }
            })
            .await
            .map_err(|error| error.to_string());
            input.emit(ImagesPageMsg::DownloadFinished(id, result));
        });
    }

    fn play(&mut self, index: usize, sender: &ComponentSender<Self>) {
        let Some(entry) = self.entries.get(index).cloned() else {
            return;
        };
        if index != self.selected {
            return;
        }
        if self.running.is_some()
            || self
                .states
                .iter()
                .any(|state| matches!(state, ImagePhase::Starting | ImagePhase::Stopping))
        {
            return;
        }
        let path = self.paths[index].clone();
        if !image_ready(&path, &entry) {
            self.states[index] = ImagePhase::NotDownloaded;
            self.refresh();
            self.toast(sender, format!("{} is not downloaded", entry.name));
            return;
        }
        let cfg = match device_config(&entry, &path) {
            Ok(cfg) => cfg,
            Err(error) => {
                self.states[index] = ImagePhase::Failed(error.clone());
                self.refresh();
                self.toast(
                    sender,
                    format!("Failed to prepare \"{}\": {error}", entry.name),
                );
                return;
            }
        };
        let display = gtk::prelude::WidgetExt::display(&self.root_box);
        let gl = display.backend().is_wayland() && display.dmabuf_formats().n_formats() > 0;
        if !gl && cfg.gpu != GpuProfile::Software {
            self.toast(
                sender,
                "Using 2D graphics because DMA-BUF is unavailable".into(),
            );
        } else {
            self.toast(sender, format!("Starting {}…", entry.name));
        }
        self.states[index] = ImagePhase::Starting;
        self.refresh();

        let runtime_dir = default_runtime_dir();
        let input = sender.input_sender().clone();
        let id = entry.id.clone();
        relm4::spawn_blocking(move || {
            let result = VmHandle::spawn(&cfg, DisplayMode::Dbus { gl }, &runtime_dir);
            let _ = input.send(ImagesPageMsg::VmStarted(id, Box::new(cfg), result));
        });
    }

    fn stop(&mut self, sender: &ComponentSender<Self>) {
        let Some(running_id) = self.running.as_ref().map(|running| running.id.clone()) else {
            return;
        };
        let Some(index) = self.index_of(&running_id) else {
            return;
        };
        if !matches!(self.states[index], ImagePhase::Running) {
            return;
        }
        let Some(mut running) = self.running.take() else {
            return;
        };
        if let Some(boot_check) = running.boot_check.take() {
            boot_check.abort();
        }
        let id = running.id.clone();
        let Some(mut device) = running.vm.take() else {
            return;
        };
        self.states[index] = ImagePhase::Stopping;
        self.refresh();
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let stopped = tokio::time::timeout(Duration::from_secs(10), async {
                let _ = device.shutdown().await;
                while device.is_running() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await;
            if stopped.is_err() {
                device.kill();
            }
            input.emit(ImagesPageMsg::VmStopped(id));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(size_bytes: u64) -> ImageEntry {
        ImageEntry {
            id: "bliss".into(),
            name: "Bliss OS".into(),
            android_version: "Android 11".into(),
            arch: Arch::X86_64,
            kind: ImageKind::Disk,
            url: "https://example.invalid/bliss.qcow2".into(),
            parts: Vec::new(),
            sha256: Some("0".repeat(64)),
            size_bytes,
            arm_translation: None,
        }
    }

    #[test]
    fn primary_action_downloads_plays_or_shows_the_running_image() {
        let entry = make_entry(1024);
        let spec = primary_spec(&ImagePhase::NotDownloaded, &entry, false, false);
        assert_eq!(spec.label, DOWNLOAD_AND_PLAY);
        assert_eq!(spec.action, PrimaryAction::DownloadAndPlay);
        assert!(spec.sensitive);

        let spec = primary_spec(&ImagePhase::Ready, &entry, true, false);
        assert_eq!(spec.label, PLAY);
        assert_eq!(spec.action, PrimaryAction::Play);

        let spec = primary_spec(&ImagePhase::Running, &entry, true, false);
        assert_eq!(spec.label, SHOW_GAME);
        assert_eq!(spec.action, PrimaryAction::ShowGame);

        let spec = primary_spec(&ImagePhase::Ready, &entry, true, true);
        assert!(!spec.sensitive);
        assert_eq!(spec.action, PrimaryAction::None);
    }

    #[test]
    fn primary_action_reports_progress_and_allows_retry() {
        let entry = make_entry(100);
        let downloading = ImagePhase::Downloading {
            received: 50,
            total: Some(100),
        };
        let spec = primary_spec(&downloading, &entry, false, false);
        assert_eq!(spec.label, "Downloading… 50%");
        assert!(!spec.sensitive);
        assert_eq!(spec.action, PrimaryAction::None);

        let failed = ImagePhase::Failed("network unavailable".into());
        let spec = primary_spec(&failed, &entry, false, false);
        assert_eq!(spec.label, "Retry Download");
        assert_eq!(spec.action, PrimaryAction::DownloadAndPlay);
        let spec = primary_spec(&failed, &entry, true, false);
        assert_eq!(spec.label, PLAY);
        assert_eq!(spec.action, PrimaryAction::Play);

        let spec = primary_spec(&ImagePhase::Starting, &entry, true, false);
        assert!(!spec.sensitive);
        let spec = primary_spec(&ImagePhase::Stopping, &entry, true, false);
        assert!(!spec.sensitive);
    }

    #[test]
    fn download_progress_falls_back_to_catalog_size() {
        let entry = make_entry(200);
        assert_eq!(download_percent(&entry, 50, None), 25);
        assert_eq!(download_percent(&entry, 250, Some(200)), 100);
        assert_eq!(download_percent(&entry, 10, Some(0)), 5);
        assert_eq!(download_percent(&make_entry(0), 10, None), 0);
        assert_eq!(
            row_status(
                &ImagePhase::Downloading {
                    received: 50,
                    total: None
                },
                &entry
            ),
            "Downloading 25%"
        );
    }

    #[test]
    fn ready_requires_the_published_file_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bliss.qcow2");
        let entry = make_entry(4);
        assert!(!image_ready(&path, &entry));
        std::fs::write(&path, b"abc").unwrap();
        assert!(!image_ready(&path, &entry));
        std::fs::write(&path, b"abcd").unwrap();
        assert!(image_ready(&path, &entry));
        assert!(image_ready(&path, &make_entry(0)));
    }

    #[test]
    fn size_format_is_compact() {
        assert_eq!(human_size(0), "1 MiB");
        assert_eq!(human_size(512 * 1024 * 1024), "512 MiB");
        assert_eq!(human_size(1536 * 1024 * 1024), "1.5 GiB");
    }

    #[test]
    fn device_config_uses_the_catalog_identity_and_disk_boot() {
        let mut entry = make_entry(1024);
        entry.arm_translation = Some("libndk".into());
        let cfg = device_config(&entry, Path::new("/images/bliss.qcow2")).unwrap();
        assert_eq!(cfg.name, "Bliss OS");
        assert_eq!(cfg.image, PathBuf::from("/images/bliss.qcow2"));
        assert!(cfg.arm_translation);
        assert_eq!(cfg.cpus, 4);
        assert_eq!(cfg.ram_mib, 4096);
        assert!(matches!(cfg.boot, BootProfile::Disk));
    }

    #[test]
    fn package_config_reads_direct_boot_metadata() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("manifest.json"),
            r#"{"version":1,"arch":"x86_64","machine":"q35","storage":"nvme"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("cmdline"), "console=ttyS0\n").unwrap();
        for name in ["kernel", "initrd", "SHA256SUMS", "super_disk.qcow2"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let mut entry = make_entry(0);
        entry.id = "googlebook-x86_64-q35".into();
        entry.kind = ImageKind::Package;
        assert!(image_ready(dir.path(), &entry));
        let cfg = device_config(&entry, dir.path()).unwrap();
        assert_eq!(cfg.image, dir.path().join("super_disk.qcow2"));
        assert_eq!(cfg.cpus, 4);
        assert_eq!(cfg.ram_mib, 6144);
        assert_eq!(cfg.gpu, GpuProfile::Venus);
        match cfg.boot {
            BootProfile::X86_64 { cmdline, nvme } => {
                assert_eq!(cmdline, "console=ttyS0");
                assert!(nvme);
            }
            _ => panic!("expected direct boot"),
        }
    }
}
