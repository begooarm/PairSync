use crate::{
    files::{Choice, Mirror, Plan},
    net::{self, Command, Event, Lan, Peer},
};
use eframe::egui::{Color32 as C, *};
use std::{
    collections::BTreeMap,
    net::{Shutdown, SocketAddr, TcpStream},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use crate::retro::{Theme, *};
fn label(s: impl Into<String>, size: f32, c: C) -> RichText {
    RichText::new(s).size(size).color(c)
}
fn title(ui: &mut Ui, s: &str) {
    ui.label(label(s, 20., colors(ui).text).strong());
}
fn size(n: u64) -> String {
    if n >= 1048576 {
        format!("{:.1} МБ", n as f64 / 1048576.)
    } else if n >= 1024 {
        format!("{:.1} КБ", n as f64 / 1024.)
    } else {
        format!("{n} Б")
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Search,
    Connecting,
    Verify,
    Folders,
    MirrorRequest,
    MirrorPreview,
    Scanning,
    Review,
    Confirm,
    Waiting,
    Transfer,
    Done,
    Error,
}
struct Session {
    addr: SocketAddr,
    host: bool,
    tx: Sender<Command>,
    rx: Receiver<Event>,
    socket: Option<TcpStream>,
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(s) = &self.socket {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}
pub struct App {
    font_license: bool,
    theme: Theme,
    theme_path: Option<std::path::PathBuf>,
    save_error: bool,
    lan: Receiver<Lan>,
    peers: BTreeMap<SocketAddr, (String, Instant)>,
    problem: String,
    session: Option<Session>,
    page: Page,
    other: String,
    code: String,
    folder: String,
    theirs: String,
    git: bool,
    source: Option<bool>,
    mirror: Option<std::sync::Arc<Mirror>>,
    plan: Option<Plan>,
    choice: Choice,
    status: String,
    fraction: f32,
    sending: Option<bool>,
}
impl App {
    fn setup_fonts(ctx: &Context) {
        let mut fonts = FontDefinitions::default();
        if let Ok(data) = std::fs::read(r"C:\Windows\Fonts\tahoma.ttf") {
            fonts
                .font_data
                .insert("tahoma".into(), FontData::from_owned(data).into());
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .insert(0, "tahoma".into());
        }
        let mut names = vec!["Pixelify Sans".to_string(), "Tiny5".to_string()];
        fonts.font_data.insert(
            names[0].clone(),
            FontData::from_static(include_bytes!("../assets/pixelifysans/PixelifySans.ttf")).into(),
        );
        fonts.font_data.insert(
            names[1].clone(),
            FontData::from_static(include_bytes!("../assets/tiny5/Tiny5.ttf")).into(),
        );
        names.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
        fonts.families.insert(pixel_family(), names);
        ctx.set_fonts(fonts);
    }
    pub fn new(ctx: &Context) -> Self {
        Self::setup_fonts(ctx);
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = vec2(10., 7.);
        style.spacing.button_padding = vec2(14., 6.);
        style.spacing.interact_size.y = 22.;
        ctx.set_style_of(eframe::egui::Theme::Light, style.clone());
        ctx.set_style_of(eframe::egui::Theme::Dark, style);
        let theme_path = Theme::path();
        let theme = Theme::load(theme_path.as_deref());
        theme.apply(ctx);
        let (tx, lan) = mpsc::channel();
        thread::spawn(move || {
            if let Err(e) = net::discover(tx.clone()) {
                let _ = tx.send(Lan::Error(format!("{e:#}")));
            }
        });
        Self::with_receiver(lan, theme_path, theme)
    }
    fn with_receiver(
        lan: Receiver<Lan>,
        theme_path: Option<std::path::PathBuf>,
        theme: Theme,
    ) -> Self {
        Self {
            font_license: false,
            sending: None,
            theme,
            theme_path,
            save_error: false,
            lan,
            peers: BTreeMap::new(),
            problem: String::new(),
            session: None,
            page: Page::Search,
            other: String::new(),
            code: String::new(),
            folder: String::new(),
            theirs: String::new(),
            git: false,
            source: None,
            mirror: None,
            plan: None,
            choice: Choice::default(),
            status: String::new(),
            fraction: 0.,
        }
    }
    fn start(&mut self, peer: Peer, addr: SocketAddr) {
        let host = matches!(peer, Peer::Dial(_));
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        self.session = Some(Session {
            host,
            addr,
            tx,
            rx,
            socket: None,
        });
        self.page = Page::Connecting;
        thread::spawn(move || {
            if let Err(e) = net::session(peer, &events, commands) {
                let _ = events.send(Event::Failed(format!("{e:#}")));
            }
        });
    }
    fn host(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.host)
    }
    fn cancel(&mut self) {
        self.session = None;
        self.sending = None;
        self.page = Page::Search;
        self.choice = Choice::default();
        self.plan = None;
        self.git = false;
        self.source = None;
        self.mirror = None;
        self.folder.clear();
        self.theirs.clear();
        self.other.clear();
        self.status.clear();
        self.code.clear();
    }
    fn poll(&mut self) {
        while let Ok(ev) = self.lan.try_recv() {
            match ev {
                Lan::Found(addr, name) => {
                    self.peers.insert(addr, (name, Instant::now()));
                }
                Lan::Incoming(tcp) => {
                    if self.page == Page::Search
                        && let Ok(addr) = tcp.peer_addr()
                    {
                        self.start(Peer::Listen(tcp), addr)
                    }
                }
                Lan::Error(e) => self.problem = e,
            }
        }
        self.peers
            .retain(|_, (_, t)| t.elapsed() < Duration::from_secs(8));
        if let Some(s) = &mut self.session {
            while let Ok(ev) = s.rx.try_recv() {
                match ev {
                    Event::Socket(t) => s.socket = Some(t),
                    Event::Verify(name, code) => {
                        self.other = name;
                        self.code = code;
                        self.page = Page::Verify
                    }
                    Event::Connected => self.page = Page::Folders,
                    Event::Scanning => self.page = Page::Scanning,
                    Event::MirrorRequest(path, from_host) => {
                        self.theirs = path;
                        self.source = Some(from_host);
                        self.page = Page::MirrorRequest;
                    }
                    Event::MirrorPreview(plan) => {
                        self.mirror = Some(plan);
                        self.page = Page::MirrorPreview;
                    }
                    Event::Compared(path, plan) => {
                        self.theirs = path;
                        self.plan = Some(plan);
                        self.page = Page::Review
                    }
                    Event::Waiting(path) => {
                        self.theirs = path;
                        self.page = Page::Waiting
                    }
                    Event::Sending(outgoing) => self.sending = Some(outgoing),
                    Event::Progress(p, n, total) => {
                        if n >= total {
                            self.sending = None;
                        }
                        self.status = p;
                        self.fraction = n as f32 / total.max(1) as f32;
                        self.page = Page::Transfer
                    }
                    Event::Done => self.page = Page::Done,
                    Event::Failed(e) => {
                        if let Some(tcp) = s.socket.take() {
                            let _ = tcp.shutdown(Shutdown::Both);
                        }
                        self.status = e;
                        self.page = Page::Error
                    }
                }
            }
        }
    }
    fn send(&self, c: Command) {
        if let Some(s) = &self.session {
            let _ = s.tx.send(c);
        }
    }
    fn set_theme(&mut self, ctx: &Context, theme: Theme) {
        self.theme = theme;
        theme.apply(ctx);
        self.save_error = !self
            .theme_path
            .as_deref()
            .is_some_and(|p| theme.save(p).is_ok());
        ctx.request_repaint();
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            sign(ui, 24.);
            if ui
                .add(
                    Label::new(label("PairSync", 21., C::WHITE).family(pixel_family()))
                        .sense(Sense::click()),
                )
                .on_hover_text("Лицензии шрифтов")
                .clicked()
            {
                self.font_license = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (theme, name) in [
                    (Theme::Crt, "Тёмная CRT"),
                    (Theme::Classic, "Светлая"),
                    (Theme::System, "Как в Windows"),
                ] {
                    let text = if self.theme == theme {
                        format!("●  {name}")
                    } else {
                        format!("○  {name}")
                    };
                    if button(ui, &text, false) && theme != self.theme {
                        self.set_theme(ui.ctx(), theme);
                    }
                }
                ui.label(label(
                    if self.save_error {
                        "Тема не сохранена"
                    } else {
                        "Тема"
                    },
                    14.,
                    C::WHITE,
                ));
            });
        });
    }
    fn pair(&self, ui: &mut Ui) {
        card(ui, true, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 50.) / 2.;
                ui.allocate_ui(vec2(w, 46.), |ui| {
                    device(ui, &net::name(), &self.folder, true, true)
                });
                sign(ui, 26.);
                ui.allocate_ui(vec2(w, 46.), |ui| {
                    device(ui, &self.other, &self.theirs, false, true)
                });
            });
        });
    }
    fn review(&mut self, ui: &mut Ui) {
        let t = colors(ui);
        let p = self.plan.as_ref().unwrap();
        ui.horizontal(|ui| {
            title(ui, "Сравнение папок");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(label(format!("Без изменений · {}", p.same), 14., t.dim));
            });
        });
        ui.add_space(4.);
        self.pair(ui);
        for unique in [false, true] {
            let count = p.changes.iter().filter(|x| x.unique == unique).count();
            if count == 0 {
                continue;
            }
            ui.add_space(5.);
            ui.horizontal(|ui| {
                let heading = if unique {
                    "Только на одном устройстве"
                } else {
                    "Новые версии"
                };
                ui.label(label(format!("{heading} ({count})"), 16., t.text).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if unique {
                        if button(ui, "Удалить все", false) {
                            self.choice.discard = p
                                .changes
                                .iter()
                                .filter(|x| x.unique)
                                .map(|x| x.path.clone())
                                .collect();
                        }
                        if button(ui, "Сохранить все", false) {
                            self.choice.discard.clear();
                        }
                    } else {
                        ui.label(label("Заменят старые", 14., t.dim));
                    }
                });
            });
            card(ui, false, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                for (i, x) in p.changes.iter().filter(|x| x.unique == unique).enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    ui.horizontal(|ui| {
                        ui.set_min_height(28.);
                        let mut keep = !self.choice.discard.contains(&x.path);
                        if unique {
                            if ui.checkbox(&mut keep, "").changed() {
                                if keep {
                                    self.choice.discard.remove(&x.path);
                                } else {
                                    self.choice.discard.insert(x.path.clone());
                                }
                            }
                        } else {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
                            sprite(ui.painter(), r, FILE);
                        }
                        let w = ui.available_width() - 282.;
                        ui.add_sized(
                            [w, 25.],
                            Label::new(RichText::new(&x.path).monospace().size(14.))
                                .truncate()
                                .halign(Align::Min),
                        )
                        .on_hover_text(&x.path);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_sized(
                                [72., 24.],
                                Label::new(label(size(x.size), 13., t.dim)).halign(Align::Max),
                            );
                            let dir = match (keep, x.from_host) {
                                (true, true) => "Этот ПК   →   Второй ПК",
                                (true, false) => "Этот ПК   ←   Второй ПК",
                                (false, true) => "В корзину здесь",
                                (false, false) => "В корзину на втором ПК",
                            };
                            ui.label(label(dir, 14., if keep { t.accent } else { t.red }));
                        });
                    });
                }
            });
            if unique {
                ui.label(label("Отмеченные файлы скопируются на второе устройство. Остальные попадут в корзину.",14.,t.dim));
            }
        }
        if self.git {
            ui.add_space(6.);
            ui.label(label("Папка .git целиком", 16., t.text).strong());
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.choice.git_from_host, None, "Пропустить");
                for (i, s) in p.git_sizes.iter().enumerate() {
                    if let Some(n) = s {
                        ui.radio_value(
                            &mut self.choice.git_from_host,
                            Some(i == 0),
                            named_text(
                                "Из ",
                                &if i == 0 {
                                    net::name()
                                } else {
                                    self.other.clone()
                                },
                                &format!(" · {}", size(*n)),
                                14.,
                                t.text,
                            ),
                        );
                    }
                }
            });
            if p.git_sizes == [None, None] {
                ui.label(label(
                    "Нет доступной .git или перенос не включён на обоих устройствах",
                    14.,
                    t.dim,
                ));
            }
        }
        if p.changes.is_empty() {
            ui.label(label(
                "Нет различий по времени изменения файлов",
                16.,
                t.accent,
            ));
        }
    }
    fn content(&mut self, ui: &mut Ui) {
        let t = colors(ui);
        if matches!(self.page, Page::MirrorRequest | Page::MirrorPreview) {
            title(ui, "Полная замена папки");
            let local = net::name();
            let here = (&local, &self.folder);
            let there = (&self.other, &self.theirs);
            let (src, dst) = if self.source == Some(self.host()) {
                (here, there)
            } else {
                (there, here)
            };
            card(ui, true, |ui| {
                ui.label(named_text("Взять копию с ", src.0, "", 17., t.accent));
                ui.label(src.1);
                ui.add_space(8.);
                ui.label(named_text("Заменить папку на ", dst.0, "", 17., t.red));
                ui.label(dst.1);
            });
            ui.label("Копируем файлы независимо от даты, включая .env. Старая версия папки попадёт в корзину.");
            ui.label(".git, node_modules, .venv, __pycache__, dist и build останутся на своих устройствах.");
            if let Some(plan) = &self.mirror {
                ui.add_space(12.);
                ui.label(format!(
                    "Файлов · {}    Папок · {}    Объём · {}",
                    plan.changes.len(),
                    plan.dirs,
                    size(plan.bytes)
                ));
                if plan.changes.is_empty() {
                    ui.colored_label(t.red, "В источнике нет файлов для переноса. Текущие файлы, кроме исключений, попадут в корзину.");
                }
                if !plan.removed.is_empty() {
                    ui.colored_label(
                        t.red,
                        format!("Нет в новой версии · {}", plan.removed.len()),
                    );
                    for path in &plan.removed {
                        ui.monospace(path);
                    }
                }
            }
            return;
        }

        if self.page == Page::Review {
            return self.review(ui);
        }
        if self.page == Page::Confirm {
            title(ui, "Подтверди изменения");
            if !self.choice.discard.is_empty() {
                ui.label("Эти файлы переместятся в корзину на устройстве, где они есть.");
            }
            for p in &self.choice.discard {
                let here = self
                    .plan
                    .as_ref()
                    .unwrap()
                    .changes
                    .iter()
                    .any(|x| &x.path == p && x.from_host);
                ui.label(named_text(
                    "",
                    &if here {
                        net::name()
                    } else {
                        self.other.clone()
                    },
                    &format!("   ·   {p}"),
                    15.,
                    t.red,
                ));
            }
            if let Some(h) = self.choice.git_from_host {
                ui.label(named_text(
                    "Заменить .git целиком на ",
                    &if h { self.other.clone() } else { net::name() },
                    ". Закрой программы, работающие с Git.",
                    16.,
                    t.red,
                ));
            }
            return;
        }
        ui.vertical_centered(|ui| self.center(ui));
    }
    fn center(&mut self, ui: &mut Ui) {
        let t = colors(ui);
        ui.add_space(28.);
        if self.page == Page::Transfer {
            exchange(ui, self.sending);
        } else {
            sign(ui, 64.);
        }
        ui.add_space(10.);
        match self.page {
            Page::Search => {
                title(ui, "Выбери устройство");
                if !self.problem.is_empty() {
                    ui.colored_label(t.red, &self.problem);
                } else if self.peers.is_empty() {
                    ui.label(label("Ищем устройства в локальной сети…", 15., t.dim));
                    ui.label(label("Открой PairSync на втором компьютере", 14., t.dim));
                    ui.label(label("•  •  •", 16., t.accent));
                } else {
                    ui.label(label("Доступно в локальной сети", 15., t.dim));
                    ui.add_space(12.);
                    let mut dial = None;
                    for (addr, (name, _)) in &self.peers {
                        card(ui, false, |ui| {
                            ui.horizontal(|ui| {
                                ui.allocate_ui(vec2(ui.available_width() - 175., 46.), |ui| {
                                    device(ui, name, &addr.ip().to_string(), false, false)
                                });
                                if button(ui, "Подключиться", true) {
                                    dial = Some(*addr);
                                }
                            });
                        });
                    }
                    if let Some(a) = dial {
                        self.start(Peer::Dial(a), a)
                    }
                }
            }
            Page::Connecting => {
                title(ui, "Подключение…");
                ui.label(label("•  •  •", 16., t.accent));
            }
            Page::Verify => {
                ui.label(label(&self.other, 23., t.text).family(pixel_family()));
                ui.label(label(
                    self.session.as_ref().unwrap().addr.ip().to_string(),
                    14.,
                    t.dim,
                ));
                ui.label(label(&self.code, 28., t.accent).monospace());
                ui.label("Сверь код на обоих устройствах");
                if self.host() {
                    ui.label(label(
                        "Ждём подтверждения на втором устройстве…",
                        15.,
                        t.dim,
                    ));
                } else {
                    ui.label(label("Инициатор сможет обновлять файлы и перемещать их в корзину в выбранной папке.",15.,t.dim));
                    if button(ui, "Принять", true) {
                        self.send(Command::Accept);
                    }
                }
            }
            Page::Folders => {
                title(ui, "Папки для синхронизации");
                ui.label(named_text("Подключено к ", &self.other, "", 15., t.dim));
                ui.add_space(12.);
                if self.folder.is_empty() {
                    ui.label("Выбери локальную папку на этом устройстве");
                    if self.host() {
                        ui.radio_value(
                            &mut self.source,
                            None,
                            "Синхронизировать по дате изменений",
                        );
                        ui.radio_value(
                            &mut self.source,
                            Some(true),
                            named_text("Взять всё с этого ПК (", &net::name(), ")", 15., t.text),
                        );
                        ui.radio_value(
                            &mut self.source,
                            Some(false),
                            named_text("Взять всё со второго ПК (", &self.other, ")", 15., t.text),
                        );
                    }
                    if self.source.is_none() {
                        ui.horizontal(|ui| {
                            ui.add_space(((ui.available_width() - 335.) / 2.).max(0.));
                            ui.checkbox(&mut self.git, "Разрешить перенос .git целиком");
                        });
                        if self.git {
                            ui.colored_label(
                                t.dim,
                                "Включи на обоих устройствах. Только для доверенного репозитория.",
                            );
                        }
                    } else {
                        ui.colored_label(
                            t.red,
                            "Старая версия попадёт в корзину. Пропускаем .git, node_modules, .venv, __pycache__, dist и build.",
                        );
                    }
                    if button(ui, "Выбрать папку", true)
                        && let Some(p) = rfd::FileDialog::new()
                            .set_title("Папка для синхронизации")
                            .pick_folder()
                    {
                        self.folder = p.display().to_string();
                        self.send(Command::Folder(p, self.git, self.source));
                    }
                    ui.add_space(10.);
                    ui.label(label("Включая скрытые файлы и .env", 14., t.dim));
                    if self.source.is_none() {
                        ui.label(label(
                        "При синхронизации по дате пропускаем node_modules, .venv, __pycache__, dist и build",
                        14.,
                        t.dim,
                    ));
                        if !self.host() {
                            ui.label("Для полной замены потребуется отдельное подтверждение.");
                        }
                    }
                } else {
                    ui.label(&self.folder);
                    ui.label(label("Ждём выбора папки на втором устройстве…", 15., t.dim));
                    ui.label(label("•  •  •", 16., t.accent));
                }
            }
            Page::Scanning => {
                title(ui, "Сравниваем файлы…");
                ui.label(label("•  •  •", 16., t.accent));
            }
            Page::Waiting => {
                title(ui, "Папки готовы");
                if self.host() {
                    ui.label("Ждём разрешения на полную замену со второго устройства…");
                    self.pair(ui);
                    return;
                }
                ui.label(named_text(
                    "Решение о переносе принимает ",
                    &self.other,
                    "",
                    14.,
                    t.text,
                ));
                ui.add_space(15.);
                self.pair(ui);
            }
            Page::Transfer => {
                title(ui, "Синхронизация");
                ui.add(Label::new(&self.status).truncate())
                    .on_hover_text(&self.status);
                progress(ui, self.fraction);
            }
            Page::Done => {
                title(ui, "Синхронизация завершена");
                if self.source.is_some() {
                    ui.label("Папка заменена. Источник остался без изменений.");
                    ui.label("Старая версия в корзине на устройстве, где заменили папку.");
                    return;
                }
                ui.label(label(
                    "Изменения применены на обоих устройствах",
                    15.,
                    t.dim,
                ));
                ui.add_space(15.);
                self.pair(ui);
            }
            Page::Error => {
                title(ui, "Синхронизация остановлена");
                ui.colored_label(t.red, &self.status);
                ui.label(label("Проверь соединение и сравни папки заново. Часть изменений уже могла примениться.",15.,t.dim));
            }
            _ => {}
        }
    }
    fn footer(&mut self, ui: &mut Ui) {
        let t = colors(ui);
        ui.horizontal(|ui| {
            ui.set_min_height(40.);
            match self.page {
                Page::Search => device(ui, &net::name(), "Это устройство", true, false),
                Page::MirrorRequest | Page::MirrorPreview => {
                    if button(ui, "Отмена", false) {
                        self.cancel();
                        return;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let preview = self.page == Page::MirrorPreview;
                        let caption = if preview {
                            "Заменить папку"
                        } else if self.source == Some(true) {
                            "Разрешить замену здесь"
                        } else {
                            "Разрешить отправку всей папки"
                        };
                        if button(ui, caption, true) {
                            self.send(Command::Accept);
                            self.page = if preview {
                                Page::Transfer
                            } else {
                                Page::Scanning
                            };
                            self.fraction = 0.;
                            self.status = "Подготовка…".into();
                        }
                    });
                }
                Page::Done | Page::Error => {
                    if button(ui, "К устройствам", true) {
                        self.cancel();
                    }
                }
                Page::Transfer => {
                    ui.label("Не закрывай PairSync до завершения");
                }
                Page::Review => {
                    let plan = self.plan.as_ref().unwrap();
                    let (count, n) = plan.summary(&self.choice);
                    let del = self.choice.discard.len();
                    let git = self.choice.git_from_host.is_some();
                    if button(ui, "Отмена", false) {
                        self.cancel();
                        return;
                    }
                    ui.label(format!("К передаче · {count}  /  {}", size(n)));
                    if del > 0 {
                        ui.colored_label(t.red, format!("В корзину {del}"));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, "Синхронизировать", true) {
                            if del > 0 || git {
                                self.page = Page::Confirm;
                            } else {
                                self.apply();
                            }
                        }
                    });
                }
                Page::Confirm => {
                    if button(ui, "Вернуться", false) {
                        self.page = Page::Review;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, "Подтвердить и продолжить", true) {
                            self.apply();
                        }
                    });
                }
                _ => {
                    if button(
                        ui,
                        if self.page == Page::Verify && !self.host() {
                            "Отклонить"
                        } else {
                            "Отмена"
                        },
                        false,
                    ) {
                        self.cancel();
                    }
                }
            }
        });
    }
    fn apply(&mut self) {
        self.send(Command::Apply(self.choice.clone()));
        self.page = Page::Transfer;
        self.status = "Подготовка…".into();
        self.fraction = 0.;
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll();
        self.render(ctx);
    }
}
impl App {
    fn render(&mut self, ctx: &Context) {
        Window::new("Pixelify Sans и Tiny5 · SIL OFL")
            .open(&mut self.font_license)
            .vscroll(true)
            .default_width(510.)
            .show(ctx, |ui| {
                ui.label(include_str!("../assets/pixelifysans/OFL.txt"));
                ui.label(include_str!("../assets/tiny5/OFL.txt"));
            });
        ctx.request_repaint_after(Duration::from_millis(if self.page == Page::Transfer {
            60
        } else {
            250
        }));
        let t = if ctx.style().visuals.dark_mode {
            Theme::Crt
        } else {
            Theme::Classic
        }
        .palette();
        let bar = Frame::new()
            .fill(t.bar)
            .inner_margin(Margin::symmetric(16, 6));
        TopBottomPanel::top("top")
            .frame(bar)
            .show(ctx, |ui| self.header(ui));
        TopBottomPanel::bottom("bottom")
            .frame(
                Frame::new()
                    .fill(t.bg)
                    .inner_margin(Margin::symmetric(22, 12)),
            )
            .show(ctx, |ui| self.footer(ui));
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(t.bg)
                    .inner_margin(Margin::symmetric(26, 16)),
            )
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt(self.page as u8)
                    .show(ui, |ui| self.content(ui));
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_theme_during_sync() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("PairSync/theme.txt");
        let ctx = Context::default();
        App::setup_fonts(&ctx);
        let mut app = App::with_receiver(
            mpsc::channel().1,
            Some(path.clone()),
            Theme::load(Some(&path)),
        );
        assert_eq!(app.theme, Theme::System);
        app.theme.apply(&ctx);
        app.choice.discard.insert("notes.md".into());
        app.page = Page::Review;
        app.plan = Some(Plan {
            changes: vec![crate::files::Change {
                path: "notes.md".into(),
                from_host: true,
                unique: true,
                size: 45,
            }],
            same: 0,
            git_sizes: [None, None],
        });
        let frame = |app: &mut App, events: Vec<eframe::egui::Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 720.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.render(ctx));
        };
        let click = |app: &mut App, x: f32| {
            let pos = pos2(x, 21.);
            frame(app, vec![eframe::egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    app,
                    vec![eframe::egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
        };
        frame(&mut app, vec![]);
        click(&mut app, 750.);
        assert_eq!(app.theme, Theme::Crt);
        assert_eq!(Theme::load(Some(&path)), Theme::Crt);
        assert!(app.page == Page::Review && app.choice.discard.contains("notes.md"));
        app.page = Page::Transfer;
        app.fraction = 0.75;
        app.sending = Some(true);
        click(&mut app, 635.);
        assert_eq!(app.theme, Theme::Classic);
        assert_eq!(Theme::load(Some(&path)), Theme::Classic);
        let windows_theme = |app: &mut App, mode| {
            let _ = ctx.run(
                RawInput {
                    system_theme: Some(mode),
                    ..Default::default()
                },
                |ctx| app.render(ctx),
            );
            ctx.style().visuals.panel_fill
        };
        use eframe::egui::Theme::{Dark, Light};
        assert_eq!(windows_theme(&mut app, Dark), Theme::Classic.palette().bg);
        click(&mut app, 510.);
        assert_eq!(app.theme, Theme::System);
        assert_eq!(Theme::load(Some(&path)), Theme::System);
        assert_eq!(windows_theme(&mut app, Light), Theme::Classic.palette().bg);
        assert_eq!(windows_theme(&mut app, Dark), Theme::Crt.palette().bg);
        assert!(app.page == Page::Transfer && app.choice.discard.contains("notes.md"));
        assert_eq!(app.fraction, 0.75);
        assert_eq!(icon().rgba.len(), 64 * 64 * 4);
    }
}
