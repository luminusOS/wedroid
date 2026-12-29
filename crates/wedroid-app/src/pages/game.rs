use std::path::PathBuf;

use relm4::gtk::prelude::*;
use relm4::prelude::*;
use relm4::{gtk, spawn_local};
use wedroid_vm::qemu::display_address;

async fn connect_display(socket: PathBuf) -> Result<gio::DBusConnection, String> {
    let connection = gio::DBusConnection::for_address_future(
        &display_address(&socket),
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
    )
    .await
    .map_err(|e| e.to_string())?;
    for _ in 0..100 {
        let reply = connection
            .call_future(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "NameHasOwner",
                Some(&("org.qemu",).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
            )
            .await
            .map_err(|e| e.to_string())?;
        if reply.get::<(bool,)>() == Some((true,)) {
            return Ok(connection);
        }
        gtk::glib::timeout_future(std::time::Duration::from_millis(100)).await;
    }
    Err("QEMU did not register a display within 10 seconds".into())
}

pub struct GamePage {
    display: mks::Display,
    status: String,
    connection: Option<gio::DBusConnection>,
    session: Option<mks::Session>,
    screen: Option<mks::Screen>,
}

pub enum GamePageMsg {
    Connect {
        device: String,
        socket: PathBuf,
    },
    Connected {
        device: String,
        connection: gio::DBusConnection,
        session: mks::Session,
        screen: mks::Screen,
    },
    Failed {
        device: String,
        error: String,
    },
    Disconnect,
}

impl std::fmt::Debug for GamePageMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect { device, socket } => f
                .debug_struct("Connect")
                .field("device", device)
                .field("socket", socket)
                .finish(),
            Self::Connected { device, .. } => f
                .debug_struct("Connected")
                .field("device", device)
                .finish_non_exhaustive(),
            Self::Failed { device, error } => f
                .debug_struct("Failed")
                .field("device", device)
                .field("error", error)
                .finish(),
            Self::Disconnect => f.write_str("Disconnect"),
        }
    }
}

#[relm4::component(pub)]
impl SimpleComponent for GamePage {
    type Init = ();
    type Input = GamePageMsg;
    type Output = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            add_css_class: "view",

            #[local_ref]
            display -> mks::Display {
                set_hexpand: true,
                set_vexpand: true,
            },

            gtk::Label {
                #[watch]
                set_label: &model.status,
                set_margin_all: 12,
                add_css_class: "dim-label",
            },
        }
    }

    fn init(
        _init: Self::Init,
        _root: Self::Root,
        _sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            display: mks::Display::new(),
            status: "No running image".into(),
            connection: None,
            session: None,
            screen: None,
        };
        let display = model.display.clone();
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            GamePageMsg::Connect { device, socket } => {
                self.status = format!("Connecting to {device} display...");
                self.display.set_screen(None);
                self.connection = None;
                self.session = None;
                self.screen = None;

                let input = sender.input_sender().clone();
                spawn_local(async move {
                    let result = connect_display(socket).await.and_then(|connection| {
                        let session = mks::Session::new_for_connection(&connection)
                            .map_err(|e| e.to_string())?;
                        let screen = session
                            .screen()
                            .ok_or("libmks returned no screen for the QEMU session")?;
                        Ok((connection, session, screen))
                    });

                    match result {
                        Ok((connection, session, screen)) => {
                            input.emit(GamePageMsg::Connected {
                                device,
                                connection,
                                session,
                                screen,
                            });
                        }
                        Err(error) => input.emit(GamePageMsg::Failed { device, error }),
                    }
                });
            }
            GamePageMsg::Connected {
                device,
                connection,
                session,
                screen,
            } => {
                self.display.set_screen(Some(&screen));
                self.status = format!("{device} display connected");
                self.connection = Some(connection);
                self.session = Some(session);
                self.screen = Some(screen);
            }
            GamePageMsg::Failed { device, error } => {
                self.status = format!("Failed to connect {device} display: {error}");
            }
            GamePageMsg::Disconnect => {
                self.display.set_screen(None);
                self.screen = None;
                self.session = None;
                self.connection = None;
                self.status = "No running image".into();
            }
        }
    }
}
