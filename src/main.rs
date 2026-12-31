#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! 绿启 —— 桌面便携启动器
//! Lucy/Rolan 形态的启动面板 + 绿色软件便携运行引擎。
//! P0 MVP：分组 / 标签 / 搜索 / 图标网格 / 拖拽添加 / 启动调度 / 便携包环境准备。


use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

// ============================== 数据模型 ==============================

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ItemKind {
    PortableApp,
    Program,
    Folder,
    File,
    Url,
    SystemAction,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Item {
    id: String,
    name: String,
    kind: ItemKind,
    /// 相对启动器根目录的路径，或 URL，或系统动作名
    target: String,
    #[serde(default)]
    arguments: Vec<String>,
    group: String,
    #[serde(default)]
    tags: Vec<String>,
    /// 搜索关键字（拼音 / 英文别名）
    #[serde(default)]
    keywords: String,
    /// 图标底色 #RRGGBB
    #[serde(default = "default_color")]
    color: String,
    #[serde(default)]
    launch_count: u64,
}

fn default_color() -> String {
    "#475569".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Group {
    id: String,
    name: String,
    color: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Store {
    groups: Vec<Group>,
    items: Vec<Item>,
    #[serde(default)]
    dark: bool,
    #[serde(default = "default_icon_size")]
    icon_size: f32,
    #[serde(default = "default_hotkey")]
    hotkey: String,
    #[serde(default = "default_true")]
    edge_hide: bool,
}

fn default_hotkey() -> String {
    "Alt+Space".into()
}
fn default_true() -> bool {
    true
}

fn default_icon_size() -> f32 {
    46.0
}

impl Default for Store {
    fn default() -> Self {
        Self::seed()
    }
}

impl Store {
    fn seed() -> Self {
        let groups = vec![
            Group { id: "fav".into(), name: "常用".into(), color: "#f59e0b".into() },
            Group { id: "dev".into(), name: "开发工具".into(), color: "#0ea5e9".into() },
            Group { id: "office".into(), name: "办公".into(), color: "#a78bfa".into() },
            Group { id: "web".into(), name: "网址".into(), color: "#f472b6".into() },
            Group { id: "sys".into(), name: "系统".into(), color: "#94a3b8".into() },
        ];
        let mk = |id: &str, name: &str, kind: ItemKind, target: &str, group: &str,
                  tags: &[&str], keywords: &str, color: &str| Item {
            id: id.into(),
            name: name.into(),
            kind,
            target: target.into(),
            arguments: vec![],
            group: group.into(),
            tags: tags.iter().map(|s| s.to_string()).collect(),
            keywords: keywords.into(),
            color: color.into(),
            launch_count: 0,
        };
        let items = vec![
            mk("keil", "Keil uVision5", ItemKind::PortableApp, "apps/Keil", "dev",
               &["开发", "调试"], "keil mdk arm", "#2563eb"),
            mk("cubemx", "STM32CubeMX", ItemKind::PortableApp, "apps/STM32CubeMX", "dev",
               &["开发"], "stm32 cubemx", "#0891b2"),
            mk("serial", "串口调试助手", ItemKind::PortableApp, "apps/SerialTool", "dev",
               &["调试"], "chuankou serial uart", "#059669"),
            mk("mobaxterm", "MobaXterm", ItemKind::PortableApp, "apps/MobaXterm", "dev",
               &["调试", "远程"], "moba ssh terminal", "#7c3aed"),
            mk("7zip", "7-Zip", ItemKind::PortableApp, "apps/7-Zip", "fav",
               &["工具"], "7zip yasuo", "#64748b"),
            mk("chrome", "Chrome", ItemKind::Program,
               "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "fav",
               &["浏览器"], "chrome liulanqi", "#d97706"),
            mk("notepad", "记事本", ItemKind::Program, "notepad.exe", "office",
               &["文档"], "jishiben notepad", "#0284c7"),
            mk("calc", "计算器", ItemKind::Program, "calc.exe", "office",
               &["工具"], "jisuanqi calc", "#475569"),
            mk("github", "GitHub", ItemKind::Url, "https://github.com/", "web",
               &["开发"], "github git daima", "#24292e"),
            mk("control", "控制面板", ItemKind::SystemAction, "control_panel", "sys",
               &["系统"], "kongzhimianban control", "#334155"),
            mk("env", "环境变量", ItemKind::SystemAction, "env_vars", "sys",
               &["系统", "开发"], "huanjingbianliang env path", "#0f766e"),
            mk("lock", "锁屏", ItemKind::SystemAction, "lock", "sys",
               &["系统"], "suoping lock", "#111827"),
        ];
        Store {
            groups,
            items,
            dark: true,
            icon_size: 46.0,
            hotkey: default_hotkey(),
            edge_hide: true,
        }
    }
}

// ============================== 便携包 manifest ==============================

#[derive(Debug, Deserialize)]
struct Manifest {
    app: ManifestApp,
    #[serde(default)]
    environment: HashMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
struct ManifestApp {
    #[allow(dead_code)]
    name: Option<String>,
    executable: String,
    working_dir: Option<String>,
    #[serde(default)]
    arguments: Vec<String>,
}

// ============================== 应用状态 ==============================

struct App {
    root: PathBuf,
    store: Store,
    cur_group: String,
    cur_tag: String,
    query: String,
    toast: Option<(String, Instant)>,
    running: HashMap<String, Child>,
    pinned: bool,
    import_rx: Option<std::sync::mpsc::Receiver<ImportMsg>>,
    importing: Option<String>,
    import_progress: Option<(String, Option<f32>)>,
    rename_id: Option<String>,
    rename_text: String,
    rename_also_file: bool,
    #[cfg(windows)]
    tray: Option<tray_icon::TrayIcon>,
    #[cfg(windows)]
    hotkey_mgr: Option<global_hotkey::GlobalHotKeyManager>,
    hotkey_id: Option<u32>,
    show_settings: bool,
    hotkey_text: String,
    visible: bool,
    edge_hidden: Option<Edge>,
    shown_pos: Option<egui::Pos2>,
    last_pointer_inside: Instant,
    quitting: bool,
    wake_toggle: std::sync::Arc<std::sync::atomic::AtomicBool>,
    wake_quit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    hwnd: std::sync::Arc<std::sync::atomic::AtomicIsize>,
    edge_restore: std::sync::Arc<std::sync::Mutex<Option<(i32, i32)>>>,
    update_rx: Option<std::sync::mpsc::Receiver<Result<Option<(String, String)>, String>>>,
    update_available: Option<(String, String)>,
    updating: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Left,
    Right,
    Top,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        log_line("App::new start");
        install_cjk_font(&cc.egui_ctx);
        log_line("font installed");
        let root = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let store = load_store(&root);
        let cur_group = store
            .groups
            .first()
            .map(|g| g.id.clone())
            .unwrap_or_else(|| "fav".into());
        let mut app = App {
            root,
            store,
            cur_group,
            cur_tag: "全部".into(),
            query: String::new(),
            toast: None,
            running: HashMap::new(),
            pinned: false,
            import_rx: None,
            importing: None,
            import_progress: None,
            rename_id: None,
            rename_text: String::new(),
            rename_also_file: false,
            #[cfg(windows)]
            tray: None,
            #[cfg(windows)]
            hotkey_mgr: None,
            hotkey_id: None,
            show_settings: false,
            hotkey_text: String::new(),
            visible: true,
            edge_hidden: None,
            shown_pos: None,
            last_pointer_inside: Instant::now(),
            quitting: false,
            wake_toggle: Default::default(),
            wake_quit: Default::default(),
            hwnd: Default::default(),
            edge_restore: Default::default(),
            update_rx: None,
            update_available: None,
            updating: false,
        };
        app.hotkey_text = app.store.hotkey.clone();
        #[cfg(windows)]
        {
            // 参考同类 egui 托盘应用的做法：窗口隐藏后 update 停摆，
            // 托盘/快捷键事件必须由独立后台线程轮询，并直接用 Win32 显隐窗口。
            let ctx = cc.egui_ctx.clone();
            let toggle = app.wake_toggle.clone();
            let quit = app.wake_quit.clone();
            let hwnd = app.hwnd.clone();
            let edge_restore = app.edge_restore.clone();
            std::thread::spawn(move || loop {
                while let Ok(event) = tray_icon::TrayIconEvent::receiver().try_recv() {
                    if let tray_icon::TrayIconEvent::Click {
                        button: tray_icon::MouseButton::Left,
                        button_state: tray_icon::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        win32_toggle_window(&hwnd, &edge_restore);
                        toggle.store(true, std::sync::atomic::Ordering::SeqCst);
                        ctx.request_repaint();
                    }
                }
                while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
                    match event.id.as_ref() {
                        "toggle" => {
                            win32_toggle_window(&hwnd, &edge_restore);
                            toggle.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        "quit" => {
                            win32_show_window(&hwnd);
                            quit.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        _ => {}
                    }
                    ctx.request_repaint();
                }
                while let Ok(event) =
                    global_hotkey::GlobalHotKeyEvent::receiver().try_recv()
                {
                    if event.state == global_hotkey::HotKeyState::Pressed {
                        win32_toggle_window(&hwnd, &edge_restore);
                        toggle.store(true, std::sync::atomic::Ordering::SeqCst);
                        ctx.request_repaint();
                    }
                }
                std::thread::sleep(Duration::from_millis(80));
            });
        }
        // 清理上次升级留下的旧 exe
        let _ = std::fs::remove_file(app.root.join("launcher.old.exe"));
        app.check_update();
        app.init_tray();
        app.register_hotkey(&app.store.hotkey.clone());
        app.apply_theme(&cc.egui_ctx);
        app
    }

    #[cfg(not(windows))]
    fn init_tray(&mut self) {}
    #[cfg(windows)]
    fn init_tray(&mut self) {
        use tray_icon::menu::{Menu, MenuItem};
        let menu = Menu::new();
        let toggle = MenuItem::with_id("toggle", "显示 / 隐藏", true, None);
        let quit = MenuItem::with_id("quit", "退出绿启", true, None);
        let _ = menu.append_items(&[&toggle, &quit]);
        let icon = tray_icon::Icon::from_rgba(
            include_bytes!("../assets/icon64.rgba").to_vec(),
            64,
            64,
        )
        .ok();
        let mut builder = tray_icon::TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("绿启 · 桌面便携启动器");
        if let Some(icon) = icon {
            builder = builder.with_icon(icon);
        }
        match builder.build() {
            Ok(tray) => self.tray = Some(tray),
            Err(e) => log_line(&format!("tray init failed: {e}")),
        }
    }

    #[cfg(not(windows))]
    fn register_hotkey(&mut self, _text: &str) -> Result<(), String> {
        Ok(())
    }
    #[cfg(windows)]
    fn register_hotkey(&mut self, text: &str) -> Result<(), String> {
        use global_hotkey::hotkey::{Code, HotKey, Modifiers};
        let mut mods = Modifiers::empty();
        let mut code: Option<Code> = None;
        for part in text.split('+') {
            match part.trim().to_lowercase().as_str() {
                "alt" => mods |= Modifiers::ALT,
                "ctrl" | "control" => mods |= Modifiers::CONTROL,
                "shift" => mods |= Modifiers::SHIFT,
                "win" | "super" | "meta" => mods |= Modifiers::SUPER,
                "space" => code = Some(Code::Space),
                other if other.len() == 1 => {
                    let c = other.chars().next().unwrap().to_ascii_uppercase();
                    code = match c {
                        'A' => Some(Code::KeyA), 'B' => Some(Code::KeyB),
                        'C' => Some(Code::KeyC), 'D' => Some(Code::KeyD),
                        'E' => Some(Code::KeyE), 'F' => Some(Code::KeyF),
                        'G' => Some(Code::KeyG), 'H' => Some(Code::KeyH),
                        'I' => Some(Code::KeyI), 'J' => Some(Code::KeyJ),
                        'K' => Some(Code::KeyK), 'L' => Some(Code::KeyL),
                        'M' => Some(Code::KeyM), 'N' => Some(Code::KeyN),
                        'O' => Some(Code::KeyO), 'P' => Some(Code::KeyP),
                        'Q' => Some(Code::KeyQ), 'R' => Some(Code::KeyR),
                        'S' => Some(Code::KeyS), 'T' => Some(Code::KeyT),
                        'U' => Some(Code::KeyU), 'V' => Some(Code::KeyV),
                        'W' => Some(Code::KeyW), 'X' => Some(Code::KeyX),
                        'Y' => Some(Code::KeyY), 'Z' => Some(Code::KeyZ),
                        '0' => Some(Code::Digit0), '1' => Some(Code::Digit1),
                        '2' => Some(Code::Digit2), '3' => Some(Code::Digit3),
                        '4' => Some(Code::Digit4), '5' => Some(Code::Digit5),
                        '6' => Some(Code::Digit6), '7' => Some(Code::Digit7),
                        '8' => Some(Code::Digit8), '9' => Some(Code::Digit9),
                        _ => None,
                    };
                }
                other => {
                    code = match other {
                        "f1" => Some(Code::F1), "f2" => Some(Code::F2),
                        "f3" => Some(Code::F3), "f4" => Some(Code::F4),
                        "f5" => Some(Code::F5), "f6" => Some(Code::F6),
                        "f7" => Some(Code::F7), "f8" => Some(Code::F8),
                        "f9" => Some(Code::F9), "f10" => Some(Code::F10),
                        "f11" => Some(Code::F11), "f12" => Some(Code::F12),
                        _ => None,
                    };
                }
            }
        }
        let code = code.ok_or_else(|| format!("无法识别的快捷键：{text}"))?;
        if self.hotkey_mgr.is_none() {
            self.hotkey_mgr = global_hotkey::GlobalHotKeyManager::new().ok();
        }
        let mgr = self
            .hotkey_mgr
            .as_ref()
            .ok_or("全局快捷键管理器初始化失败")?;
        if let Some(old_id) = self.hotkey_id.take() {
            let _ = mgr.unregister(global_hotkey::hotkey::HotKey::new(None, Code::Space));
            let _ = old_id;
        }
        let hotkey = HotKey::new(Some(mods), code);
        mgr.register(hotkey)
            .map_err(|e| format!("快捷键注册失败（可能被占用）：{e}"))?;
        self.hotkey_id = Some(hotkey.id());
        Ok(())
    }

    fn toggle_visible(&mut self, ctx: &egui::Context) {
        if self.visible {
            self.hide_to_tray(ctx);
        } else {
            self.visible = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.visible = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_visuals(if self.store.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
    }

    fn persist(&self) {
        let dir = self.root.join("data");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(json) = serde_json::to_string_pretty(&self.store) {
            let _ = std::fs::write(dir.join("launcher.json"), json);
        }
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn visible_items(&self) -> Vec<Item> {
        if !self.query.trim().is_empty() {
            let qs: Vec<String> = self
                .query
                .to_lowercase()
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            return self
                .store
                .items
                .iter()
                .filter(|it| {
                    qs.iter().all(|q| {
                        it.name.to_lowercase().contains(q)
                            || it.keywords.to_lowercase().contains(q)
                    })
                })
                .cloned()
                .collect();
        }
        self.store
            .items
            .iter()
            .filter(|it| {
                it.group == self.cur_group
                    && (self.cur_tag == "全部" || it.tags.contains(&self.cur_tag))
            })
            .cloned()
            .collect()
    }

    fn tags_of_group(&self) -> Vec<String> {
        let mut tags = vec!["全部".to_string()];
        for it in self.store.items.iter().filter(|i| i.group == self.cur_group) {
            for t in &it.tags {
                if !tags.contains(t) {
                    tags.push(t.clone());
                }
            }
        }
        tags
    }

    fn poll_running(&mut self) {
        self.running.retain(|_, child| match child.try_wait() {
            Ok(Some(_)) => false,
            Ok(None) => true,
            Err(_) => false,
        });
    }

    // ---------------- 启动调度 ----------------

    fn launch(&mut self, item: &Item) {
        let result = match item.kind {
            ItemKind::PortableApp => self.launch_portable(item),
            ItemKind::Program => self.launch_program(item),
            ItemKind::Folder | ItemKind::File | ItemKind::Url => {
                open_target(&self.resolve(&item.target)).map(|_| None)
            }
            ItemKind::SystemAction => system_action(&item.target).map(|_| None),
        };
        match result {
            Ok(child) => {
                if let Some(c) = child {
                    self.running.insert(item.id.clone(), c);
                }
                if let Some(it) = self.store.items.iter_mut().find(|i| i.id == item.id) {
                    it.launch_count += 1;
                }
                self.persist();
                let hint = if item.kind == ItemKind::PortableApp {
                    format!("启动 {} · 便携引擎已准备环境", item.name)
                } else {
                    format!("启动 {}", item.name)
                };
                self.toast(hint);
            }
            Err(e) => self.toast(format!("启动失败：{e}")),
        }
    }

    fn resolve(&self, target: &str) -> String {
        let p = Path::new(target);
        if p.is_absolute() || target.starts_with("http://") || target.starts_with("https://") {
            target.to_string()
        } else {
            self.root.join(p).to_string_lossy().to_string()
        }
    }

    fn detach_stdio(cmd: &mut Command) {
        // GUI 子系统进程没有有效控制台句柄，子进程继承会报 os error 6（句柄无效）
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }

    fn launch_program(&self, item: &Item) -> Result<Option<Child>, String> {
        let exe = self.resolve(&item.target);
        let mut cmd = Command::new(&exe);
        cmd.args(&item.arguments);
        Self::detach_stdio(&mut cmd);
        if let Some(parent) = Path::new(&exe).parent() {
            if parent.exists() {
                cmd.current_dir(parent);
            }
        }
        cmd.spawn().map(Some).map_err(|e| format!("{}（{e}）", item.name))
    }

    /// 便携运行引擎：读 manifest → 建数据目录 → 构造环境变量 → 启动
    fn launch_portable(&self, item: &Item) -> Result<Option<Child>, String> {
        let pkg = self.root.join(&item.target);
        let manifest_path = pkg.join("manifest.toml");
        if !manifest_path.exists() {
            return Err(format!(
                "便携包未就绪：请把软件放到 {} 并放置 manifest.toml",
                pkg.display()
            ));
        }
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("读取 manifest 失败：{e}"))?;
        let manifest: Manifest =
            toml::from_str(&text).map_err(|e| format!("manifest 解析失败：{e}"))?;

        let data = pkg.join("data");
        for sub in ["AppData/Roaming", "AppData/Local", "Temp", "registry"] {
            let _ = std::fs::create_dir_all(data.join(sub));
        }

        let expand = |s: &str| -> String {
            s.replace("${ROOT}", &pkg.to_string_lossy())
                .replace("${APP}", &pkg.join("app").to_string_lossy())
                .replace("${DATA}", &data.to_string_lossy())
                .replace("${RUNTIME}", &pkg.join("runtime").to_string_lossy())
        };

        let exe = pkg.join(&manifest.app.executable);
        if !exe.exists() {
            return Err(format!("主程序不存在：{}", exe.display()));
        }
        let mut cmd = Command::new(&exe);
        cmd.args(manifest.app.arguments.iter().map(|a| expand(a)));
        cmd.args(&item.arguments);
        let work = manifest
            .app
            .working_dir
            .as_deref()
            .map(|w| pkg.join(w))
            .unwrap_or_else(|| pkg.join("app"));
        if work.exists() {
            cmd.current_dir(&work);
        }

        // 默认环境重定向
        cmd.env("APPDATA", data.join("AppData/Roaming"));
        cmd.env("LOCALAPPDATA", data.join("AppData/Local"));
        cmd.env("TEMP", data.join("Temp"));
        cmd.env("TMP", data.join("Temp"));

        // manifest 自定义环境变量
        for (key, value) in &manifest.environment {
            match value {
                toml::Value::String(s) => {
                    cmd.env(key, expand(s));
                }
                toml::Value::Array(arr) if key == "PATH_PREPEND" => {
                    let mut paths: Vec<String> = arr
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| expand(s)))
                        .collect();
                    if let Ok(old) = std::env::var("PATH") {
                        paths.push(old);
                    }
                    let sep = if cfg!(windows) { ";" } else { ":" };
                    cmd.env("PATH", paths.join(sep));
                }
                _ => {}
            }
        }

        Self::detach_stdio(&mut cmd);
        cmd.spawn().map(Some).map_err(|e| format!("{}（{e}）", item.name))
    }

    fn apply_rename(&mut self, id: &str, name: &str, also_file: bool) {
        let Some(item) = self.store.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        if also_file {
            if self.running.contains_key(id) {
                self.toast("程序正在运行，先关掉再改文件名");
                return;
            }
            let safe: String = name
                .chars()
                .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
                .collect();
            if safe.is_empty() {
                self.toast("名字里有非法字符");
                return;
            }
            let result = match item.kind {
                ItemKind::PortableApp => {
                    let pkg = self.root.join(&item.target);
                    let manifest_path = pkg.join("manifest.toml");
                    let text = std::fs::read_to_string(&manifest_path)
                        .map_err(|e| e.to_string());
                    text.and_then(|text| {
                        let manifest: Manifest =
                            toml::from_str(&text).map_err(|e| e.to_string())?;
                        let old_exe = pkg.join(&manifest.app.executable);
                        let new_name = format!("{safe}.exe");
                        let new_exe = old_exe.with_file_name(&new_name);
                        if new_exe.exists() && new_exe != old_exe {
                            return Err(format!("{new_name} 已存在"));
                        }
                        std::fs::rename(&old_exe, &new_exe).map_err(|e| e.to_string())?;
                        let rel = manifest
                            .app
                            .executable
                            .rsplit_once('/')
                            .map(|(dir, _)| format!("{dir}/{new_name}"))
                            .unwrap_or(new_name);
                        let new_text = text.replacen(
                            &format!("\"{}\"", manifest.app.executable),
                            &format!("\"{rel}\""),
                            1,
                        );
                        std::fs::write(&manifest_path, new_text)
                            .map_err(|e| e.to_string())
                    })
                }
                ItemKind::Program => {
                    let old_path = PathBuf::from(self.resolve(&item.target));
                    let new_name = format!("{safe}.exe");
                    let new_path = old_path.with_file_name(&new_name);
                    if new_path.exists() && new_path != old_path {
                        Err(format!("{new_name} 已存在"))
                    } else {
                        std::fs::rename(&old_path, &new_path)
                            .map_err(|e| e.to_string())
                            .map(|_| {
                                if let Some(it) =
                                    self.store.items.iter_mut().find(|i| i.id == id)
                                {
                                    it.target =
                                        new_path.to_string_lossy().to_string();
                                }
                            })
                    }
                }
                _ => Err("这类项目没有 exe 文件可改".into()),
            };
            if let Err(e) = result {
                self.toast(format!("改文件名失败：{e}"));
                return;
            }
        }
        if let Some(it) = self.store.items.iter_mut().find(|i| i.id == id) {
            it.name = name.to_string();
        }
        self.persist();
        self.toast(if also_file {
            "已改名，exe 文件名同步更新"
        } else {
            "已改名"
        });
    }

    fn start_import(&mut self, installer: PathBuf) {
        if self.importing.is_some() {
            self.toast("正在导入另一个安装包，等它完成再拖");
            return;
        }
        let name = installer
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "app".into());
        let root = self.root.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.import_rx = Some(rx);
        self.importing = Some(name.clone());
        self.toast(format!("正在把 {name} 做成便携包，提取中…"));
        self.import_progress = Some(("准备提取…".into(), Some(0.0)));
        std::thread::spawn(move || {
            let result = import_installer(&root, &installer, &tx);
            let _ = tx.send(ImportMsg::Done(result));
        });
    }

    fn poll_import(&mut self) {
        let Some(rx) = &self.import_rx else { return };
        loop {
            match rx.try_recv() {
                Ok(ImportMsg::Progress(text, frac)) => {
                    self.import_progress = Some((text, frac));
                }
                Ok(ImportMsg::Done(Ok((pkg, name)))) => {
                    let target = format!("apps/{pkg}");
                    if !self.store.items.iter().any(|it| it.target == target) {
                        self.store.items.push(Item {
                            id: format!("pkg-{pkg}"),
                            name: name.clone(),
                            kind: ItemKind::PortableApp,
                            target,
                            arguments: vec![],
                            group: self.cur_group.clone(),
                            tags: vec!["便携".into()],
                            keywords: pkg.to_lowercase(),
                            color: default_color(),
                            launch_count: 0,
                        });
                        self.persist();
                    }
                    self.toast(format!("{name} 已做成便携包，点图标就能跑"));
                    self.import_rx = None;
                    self.importing = None;
                    self.import_progress = None;
                    return;
                }
                Ok(ImportMsg::Done(Err(e))) => {
                    self.toast(format!("导入失败：{e}"));
                    self.import_rx = None;
                    self.importing = None;
                    self.import_progress = None;
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.import_rx = None;
                    self.importing = None;
                    self.import_progress = None;
                    return;
                }
            }
        }
    }

    fn add_dropped(&mut self, paths: Vec<PathBuf>) {
        let mut added = 0;
        for path in paths {
            if installer_kind(&path).is_some() {
                self.start_import(path);
                continue;
            }
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "未命名".into());
            let kind = if path.is_dir() {
                ItemKind::Folder
            } else if path
                .extension()
                .map(|e| e.eq_ignore_ascii_case("exe"))
                .unwrap_or(false)
            {
                ItemKind::Program
            } else {
                ItemKind::File
            };
            let target = match path.strip_prefix(&self.root) {
                Ok(rel) => rel.to_string_lossy().to_string(),
                Err(_) => path.to_string_lossy().to_string(),
            };
            self.store.items.push(Item {
                id: format!("item-{}", self.store.items.len() + added),
                name,
                kind,
                target,
                arguments: vec![],
                group: self.cur_group.clone(),
                tags: vec![],
                keywords: String::new(),
                color: default_color(),
                launch_count: 0,
            });
            added += 1;
        }
        if added > 0 {
            self.persist();
            self.toast(format!("已添加 {added} 项到当前分组"));
        }
    }
}

fn load_store(root: &Path) -> Store {
    let path = root.join("data/launcher.json");
    let mut store = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Store>(&text).ok())
        .unwrap_or_else(Store::seed);
    // 迁移：去掉默认的「嵌入式」分组，里面的项目挪到开发工具
    let mut changed = false;
    if store.groups.iter().any(|g| g.id == "emb") {
        store.groups.retain(|g| g.id != "emb");
        for it in store.items.iter_mut() {
            if it.group == "emb" {
                it.group = "dev".into();
            }
        }
        changed = true;
    }
    // 自动发现 apps/<包>/manifest.toml，新便携包直接出现在面板里
    if let Ok(entries) = std::fs::read_dir(root.join("apps")) {
        for entry in entries.flatten() {
            let dir = entry.path();
            let manifest_path = dir.join("manifest.toml");
            if !dir.is_dir() || !manifest_path.exists() {
                continue;
            }
            let pkg = entry.file_name().to_string_lossy().to_string();
            let target = format!("apps/{pkg}");
            if store.items.iter().any(|it| it.target == target) {
                continue;
            }
            let name = std::fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|t| t.parse::<toml::Table>().ok())
                .and_then(|t| {
                    t.get("app")?
                        .get("name")?
                        .as_str()
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| pkg.clone());
            let group = if store.groups.iter().any(|g| g.id == "emb") {
                "emb"
            } else {
                "fav"
            };
            store.items.push(Item {
                id: format!("pkg-{pkg}"),
                name,
                kind: ItemKind::PortableApp,
                target,
                arguments: vec![],
                group: group.into(),
                tags: vec!["便携".into()],
                keywords: pkg.to_lowercase(),
                color: "#0ea5e9".into(),
                launch_count: 0,
            });
            changed = true;
        }
    }
    if changed || !path.exists() {
        let _ = std::fs::create_dir_all(root.join("data"));
        if let Ok(json) = serde_json::to_string_pretty(&store) {
            let _ = std::fs::write(&path, json);
        }
    }
    store
}

fn open_target(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        no_window(Command::new("explorer"))
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

fn system_action(action: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (prog, args): (&str, Vec<&str>) = match action {
            "lock" => ("rundll32.exe", vec!["user32.dll,LockWorkStation"]),
            "control_panel" => ("control.exe", vec![]),
            "env_vars" => ("rundll32.exe", vec!["sysdm.cpl,EditEnvironmentVariables"]),
            "task_manager" => ("taskmgr.exe", vec![]),
            "registry_editor" => ("regedit.exe", vec![]),
            _ => return Err(format!("未知系统动作：{action}")),
        };
        Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = action;
        Err("系统动作仅支持 Windows".into())
    }
}

fn parse_color(hex: &str) -> egui::Color32 {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            return egui::Color32::from_rgb(
                ((v >> 16) & 0xff) as u8,
                ((v >> 8) & 0xff) as u8,
                (v & 0xff) as u8,
            );
        }
    }
    egui::Color32::from_rgb(71, 85, 105)
}

/// 加载系统中文黑体，避免 egui 默认字体缺 CJK 字形
fn install_cjk_font(ctx: &egui::Context) {
    let candidates = [
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simsun.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk".to_owned(),
                egui::FontData::from_owned(bytes).into(),
            );
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .insert(0, "cjk".to_owned());
            }
            ctx.set_fonts(fonts);
            log_line(&format!("loaded CJK font: {path}"));
            return;
        }
    }
}

impl App {
    fn edge_hide_tick(&mut self, ctx: &egui::Context) {
        if !self.store.edge_hide || !self.visible {
            return;
        }
        let (outer, monitor, pointer) = ctx.input(|i| {
            (
                i.viewport().outer_rect,
                i.viewport().monitor_size,
                i.pointer.hover_pos(),
            )
        });
        let (Some(outer), Some(monitor)) = (outer, monitor) else {
            return;
        };
        if pointer.is_some() {
            self.last_pointer_inside = Instant::now();
            if let Some(_edge) = self.edge_hidden.take() {
                *self.edge_restore.lock().unwrap() = None;
                if let Some(pos) = self.shown_pos {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
                }
            }
            return;
        }
        if self.edge_hidden.is_some() {
            return;
        }
        if self.last_pointer_inside.elapsed() < Duration::from_millis(1500) {
            return;
        }
        let w = outer.width();
        let h = outer.height();
        let strip = 8.0;
        let (edge, pos) = if outer.left() <= 4.0 {
            (Edge::Left, egui::pos2(-w + strip, outer.top()))
        } else if outer.right() >= monitor.x - 4.0 {
            (Edge::Right, egui::pos2(monitor.x - strip, outer.top()))
        } else if outer.top() <= 4.0 {
            (Edge::Top, egui::pos2(outer.left(), -h + strip))
        } else {
            return;
        };
        self.shown_pos = Some(outer.min);
        *self.edge_restore.lock().unwrap() =
            Some((outer.min.x as i32, outer.min.y as i32));
        self.edge_hidden = Some(edge);
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
    }

    fn check_update(&mut self) {
        if self.update_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(fetch_latest_release());
        });
    }

    fn poll_update(&mut self) {
        let Some(rx) = &self.update_rx else { return };
        match rx.try_recv() {
            Ok(Ok(Some((version, url)))) => {
                self.toast(format!("有新版本 {version}，在设置里升级"));
                self.update_available = Some((version, url));
                self.update_rx = None;
            }
            Ok(Ok(None)) => {
                self.update_rx = None;
            }
            Ok(Err(e)) => {
                log_line(&format!("check update failed: {e}"));
                self.update_rx = None;
            }
            Err(_) => {}
        }
    }

    fn do_update(&mut self, ctx: &egui::Context) {
        let Some((version, url)) = self.update_available.clone() else {
            return;
        };
        if self.updating {
            return;
        }
        self.updating = true;
        self.toast(format!("正在下载 {version}…"));
        let root = self.root.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            match download_and_replace(&root, &url) {
                Ok(()) => {
                    log_line("update applied, restarting");
                    let exe = root.join("launcher.exe");
                    let _ = no_window(Command::new(&exe))
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                    std::process::exit(0);
                }
                Err(e) => {
                    log_line(&format!("update failed: {e}"));
                    ctx2.request_repaint();
                }
            }
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new("设置")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("唤起快捷键");
                    ui.text_edit_singleline(&mut self.hotkey_text);
                });
                ui.label("格式如 Alt+Space、Ctrl+Shift+L、Alt+F1");
                if ui.button("保存快捷键").clicked() {
                    let text = self.hotkey_text.trim().to_string();
                    match self.register_hotkey(&text) {
                        Ok(()) => {
                            self.store.hotkey = text;
                            self.persist();
                            self.toast("快捷键已生效");
                        }
                        Err(e) => self.toast(e),
                    }
                }
                ui.separator();
                if ui
                    .checkbox(&mut self.store.edge_hide, "拖到屏幕边沿自动隐藏")
                    .changed()
                {
                    self.persist();
                }
                ui.label("最小化 / 关闭按钮都会隐藏到托盘，托盘图标左键或快捷键唤起。");
                ui.separator();
                ui.label(format!("当前版本 v{}", env!("CARGO_PKG_VERSION")));
                if let Some((version, _)) = &self.update_available {
                    if ui
                        .button(format!("升级到 {version} 并重启"))
                        .clicked()
                    {
                        self.do_update(ctx);
                    }
                } else if ui.button("检查更新").clicked() {
                    self.check_update();
                    self.toast("正在检查更新…");
                }
            });
        if !open {
            self.show_settings = false;
        }
    }

}

// ============================== 界面 ==============================

impl eframe::App for App {

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        if self.hwnd.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = frame.window_handle() {
                if let RawWindowHandle::Win32(win) = handle.as_raw() {
                    self.hwnd.store(
                        win.hwnd.get(),
                        std::sync::atomic::Ordering::SeqCst,
                    );
                    log_line(&format!("hwnd captured: {}", win.hwnd.get()));
                }
            }
        }
        self.poll_running();
        if self
            .wake_toggle
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            #[cfg(windows)]
            {
                self.visible = win32_is_visible(&self.hwnd);
                if self.visible {
                    self.edge_hidden = None;
                    // 托盘/快捷键唤醒后给一段宽限期，不然贴边又立刻缩回去闪一下
                    self.last_pointer_inside = Instant::now();
                }
            }
            if self.visible {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        if self
            .wake_quit
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // 托盘 / 全局快捷键轮询（窗口隐藏时也要能唤起）
        ctx.request_repaint_after(Duration::from_millis(200));
        // 关闭按钮 / 最小化 -> 隐藏到托盘
        let (close_req, minimized) = ctx.input(|i| {
            (
                i.viewport().close_requested(),
                i.viewport().minimized.unwrap_or(false),
            )
        });
        if close_req && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }
        if minimized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            self.hide_to_tray(ctx);
        }
        self.edge_hide_tick(ctx);
        self.poll_update();
        self.settings_window(ctx);
        if !self.running.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(600));
        }

        // 拖拽添加
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.add_dropped(dropped);
        }
        self.poll_import();
        if self.importing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }

        // Esc 清空搜索
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !self.query.is_empty() {
            self.query.clear();
        }

        // ---------- 顶栏 ----------
        egui::TopBottomPanel::top("topbar").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    egui::Rounding::same(8.0),
                    egui::Color32::from_rgb(34, 197, 94),
                );
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "启",
                    egui::FontId::proportional(16.0),
                    egui::Color32::WHITE,
                );
                ui.label(egui::RichText::new("绿启").size(16.0).strong());
                ui.label(egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).size(11.0).color(ui.visuals().weak_text_color()));
                ui.add_space(6.0);

                let search = egui::TextEdit::singleline(&mut self.query)
                    .hint_text("搜索软件、文件、网址…（支持拼音首字母）")
                    .desired_width(ui.available_width() - 190.0);
                ui.add(search);
                ui.label(
                    egui::RichText::new(self.store.hotkey.clone())
                        .size(11.0)
                        .color(ui.visuals().weak_text_color()),
                );
                if ui
                    .selectable_label(self.pinned, "📌")
                    .on_hover_text("钉住面板")
                    .clicked()
                {
                    self.pinned = !self.pinned;
                }
                if ui.button("◐").on_hover_text("切换深浅主题").clicked() {
                    self.store.dark = !self.store.dark;
                    self.apply_theme(ctx);
                    self.persist();
                }
                if ui.button("⚙").on_hover_text("设置").clicked() {
                    self.show_settings = true;
                    self.hotkey_text = self.store.hotkey.clone();
                }
                if ui.button("✕").on_hover_text("隐藏到托盘").clicked() {
                    self.hide_to_tray(ctx);
                }
            });
            ui.add_space(4.0);
        });

        // ---------- 状态栏 ----------
        egui::TopBottomPanel::bottom("statusbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("共 {} 项", self.visible_items().len()))
                        .size(11.5)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.label(
                    egui::RichText::new("绿色角标 = 便携软件（免安装运行）")
                        .size(11.5)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut size = self.store.icon_size;
                    if ui
                        .add(egui::Slider::new(&mut size, 36.0..=60.0).show_value(false))
                        .changed()
                    {
                        self.store.icon_size = size;
                        self.persist();
                    }
                    ui.label(
                        egui::RichText::new("图标大小")
                            .size(11.5)
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            });
        });

        // ---------- 左侧分组 ----------
        egui::SidePanel::left("sidebar")
            .exact_width(138.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                let groups = self.store.groups.clone();
                for g in &groups {
                    let count = self.store.items.iter().filter(|i| i.group == g.id).count();
                    let selected = self.query.is_empty() && self.cur_group == g.id;
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(rect.center(), 3.5, parse_color(&g.color));
                        let label = format!("{}  {}", g.name, count);
                        if ui.selectable_label(selected, label).clicked() {
                            self.cur_group = g.id.clone();
                            self.cur_tag = "全部".into();
                            self.query.clear();
                        }
                    });
                }
                ui.add_space(8.0);
                if ui
                    .button("＋ 新建分组")
                    .on_hover_text("在当前列表末尾添加一个分组")
                    .clicked()
                {
                    let n = self.store.groups.len() + 1;
                    self.store.groups.push(Group {
                        id: format!("group-{n}"),
                        name: format!("新分组{n}"),
                        color: "#94a3b8".into(),
                    });
                    self.persist();
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("把程序 / 文件夹\n拖进来即可添加")
                        .size(11.0)
                        .color(ui.visuals().weak_text_color()),
                );
            });

        // ---------- 主区域 ----------
        let mut launch_item: Option<Item> = None;
        let mut delete_id: Option<String> = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some((text, frac)) = &self.import_progress {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "正在导入 {}：{text}",
                        self.importing.clone().unwrap_or_default()
                    ));
                });
                let bar = match frac {
                    Some(f) => egui::ProgressBar::new(*f)
                        .show_percentage()
                        .animate(true),
                    None => egui::ProgressBar::new(0.5).animate(true),
                };
                ui.add(bar);
                ui.add_space(6.0);
            }
            // 标签行
            ui.horizontal_wrapped(|ui| {
                if !self.query.trim().is_empty() {
                    let _ = ui.selectable_label(true, "搜索结果");
                } else {
                    for tag in self.tags_of_group() {
                        if ui.selectable_label(self.cur_tag == tag, &tag).clicked() {
                            self.cur_tag = tag;
                        }
                    }
                }
            });
            ui.add_space(8.0);

            let items = self.visible_items();
            if items.is_empty() {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("没有找到匹配项\n把程序、文件夹或网址拖进来即可添加")
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            }

            let icon_size = self.store.icon_size;
            let cell_w = icon_size + 44.0;
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for item in &items {
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(cell_w, icon_size + 34.0),
                            egui::Sense::click(),
                        );
                        let painter = ui.painter();
                        if response.hovered() {
                            painter.rect_filled(
                                rect,
                                egui::Rounding::same(12.0),
                                ui.visuals().widgets.hovered.bg_fill,
                            );
                        }
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(rect.center().x, rect.top() + icon_size / 2.0 + 8.0),
                            egui::vec2(icon_size, icon_size),
                        );
                        painter.rect_filled(
                            icon_rect,
                            egui::Rounding::same(12.0),
                            parse_color(&item.color),
                        );
                        let letter: String = item.name.chars().take(1).collect();
                        painter.text(
                            icon_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            letter,
                            egui::FontId::proportional(icon_size * 0.42),
                            egui::Color32::WHITE,
                        );
                        if item.kind == ItemKind::PortableApp {
                            let badge = egui::Rect::from_min_size(
                                egui::pos2(icon_rect.right() - 16.0, icon_rect.top() - 6.0),
                                egui::vec2(30.0, 15.0),
                            );
                            painter.rect_filled(
                                badge,
                                egui::Rounding::same(5.0),
                                egui::Color32::from_rgb(34, 197, 94),
                            );
                            painter.text(
                                badge.center(),
                                egui::Align2::CENTER_CENTER,
                                "便携",
                                egui::FontId::proportional(9.5),
                                egui::Color32::WHITE,
                            );
                        }
                        if self.running.contains_key(&item.id) {
                            painter.circle_filled(
                                egui::pos2(icon_rect.center().x, icon_rect.bottom() + 5.0),
                                3.0,
                                egui::Color32::from_rgb(74, 222, 128),
                            );
                        }
                        painter.text(
                            egui::pos2(rect.center().x, rect.bottom() - 12.0),
                            egui::Align2::CENTER_CENTER,
                            truncate(&item.name, 9),
                            egui::FontId::proportional(12.0),
                            ui.visuals().text_color(),
                        );

                        let response = response.on_hover_text(format!(
                            "{}\n{}{}",
                            item.name,
                            item.target,
                            if item.launch_count > 0 {
                                format!("\n已启动 {} 次", item.launch_count)
                            } else {
                                String::new()
                            }
                        ));
                        if response.clicked() {
                            launch_item = Some(item.clone());
                        }
                        response.context_menu(|ui| {
                            if ui.button("启动").clicked() {
                                launch_item = Some(item.clone());
                                ui.close_menu();
                            }
                            if ui.button("打开文件位置").clicked() {
                                let target = self.resolve(&item.target);
                                let dir = Path::new(&target)
                                    .parent()
                                    .map(|p| p.to_string_lossy().to_string())
                                    .unwrap_or(target);
                                let _ = open_target(&dir);
                                ui.close_menu();
                            }
                            if ui.button("重命名").clicked() {
                                self.rename_id = Some(item.id.clone());
                                self.rename_text = item.name.clone();
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("从面板移除").clicked() {
                                delete_id = Some(item.id.clone());
                                ui.close_menu();
                            }
                        });
                    }
                });
            });

            // 重命名弹窗
            if self.rename_id.is_some() {
                let mut open = true;
                egui::Window::new("重命名")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        let resp = ui.text_edit_singleline(&mut self.rename_text);
                        resp.request_focus();
                        ui.checkbox(&mut self.rename_also_file, "同时改真实 exe 文件名");
                        ui.horizontal(|ui| {
                            if ui.button("保存").clicked()
                                || (resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                if let Some(id) = self.rename_id.take() {
                                    let name = self.rename_text.trim().to_string();
                                    if !name.is_empty() {
                                        let also_file = self.rename_also_file;
                                        self.rename_also_file = false;
                                        self.apply_rename(&id, &name, also_file);
                                    }
                                }
                            }
                            if ui.button("取消").clicked() {
                                self.rename_id = None;
                            }
                        });
                    });
                if !open {
                    self.rename_id = None;
                }
            }

            // Toast
            if let Some((msg, at)) = &self.toast {
                if at.elapsed() < Duration::from_millis(2600) {
                    ui.add_space(6.0);
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgba_unmultiplied(34, 197, 94, 36))
                        .rounding(egui::Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.label(msg.clone());
                        });
                    ctx.request_repaint_after(Duration::from_millis(300));
                }
            }
        });

        if let Some(item) = launch_item {
            self.launch(&item);
        }
        if let Some(id) = delete_id {
            self.store.items.retain(|i| i.id != id);
            self.persist();
            self.toast("已从面板移除");
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        format!("{}…", chars[..max_chars].iter().collect::<String>())
    }
}

fn log_line(msg: &str) {
    let line = format!("[green-launcher] {msg}");
    eprintln!("{line}");
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("launcher.log"))
            {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

/// GUI 子系统进程的标准句柄是无效的，spawn 子进程会报 os error 6。
/// 启动时把三个标准句柄指向 NUL 设备，子进程继承到的就是有效句柄。
#[cfg(windows)]
fn fix_std_handles() {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            sec: *mut std::ffi::c_void,
            disposition: u32,
            flags: u32,
            template: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
        fn SetStdHandle(which: i32, handle: *mut std::ffi::c_void) -> i32;
        fn GetStdHandle(which: i32) -> *mut std::ffi::c_void;
    }
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 0x3;
    const OPEN_EXISTING: u32 = 3;
    let nul: Vec<u16> = "NUL\0".encode_utf16().collect();
    unsafe {
        for (which, access) in [
            (-10i32, GENERIC_READ),
            (-11i32, GENERIC_WRITE),
            (-12i32, GENERIC_WRITE),
        ] {
            let cur = GetStdHandle(which);
            if cur.is_null() || cur as isize == -1 {
                let h = CreateFileW(
                    nul.as_ptr(),
                    access,
                    FILE_SHARE_READ_WRITE,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                );
                if !h.is_null() && h as isize != -1 {
                    SetStdHandle(which, h);
                }
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    fix_std_handles();
    log_line(concat!("main start, version v", env!("CARGO_PKG_VERSION")));
    std::panic::set_hook(Box::new(|info| {
        log_line(&format!("PANIC: {info}"));
    }));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("绿启 v", env!("CARGO_PKG_VERSION"), " · 桌面便携启动器"))
            .with_inner_size([880.0, 560.0])
            .with_min_inner_size([640.0, 420.0])
            .with_taskbar(false)
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/icon64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    log_line("calling run_native");
    let result = eframe::run_native(
        "绿启",
        options,
        Box::new(|cc| {
            log_line("creating App");
            Ok(Box::new(App::new(cc)))
        }),
    );
    match &result {
        Ok(()) => log_line("run_native exited ok"),
        Err(e) => log_line(&format!("run_native error: {e}")),
    }
    result
}


// ============================== 安装包导入（拖拽便携化） ==============================

const INNOUNP_EXE: &[u8] = include_bytes!("../assets/innounp.exe");
const ISUNZSTD_DLL: &[u8] = include_bytes!("../assets/isunzstd.dll");
// NSIS 提取用官方 7-Zip 完整版控制台 7z.exe + 7z.dll（7za 精简版不支持 NSIS 格式）。
// 来源：7-zip.org 下载页链接的官方 7z2607-x64.exe，授权见 assets/7-Zip-License.txt。
const SEVEN_ZIP_EXE: &[u8] = include_bytes!("../assets/7z.exe");
const SEVEN_ZIP_DLL: &[u8] = include_bytes!("../assets/7z.dll");
const SEVEN_ZIP_LICENSE: &[u8] = include_bytes!("../assets/7-Zip-License.txt");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InstallerKind {
    Inno,
    Nsis,
}

impl InstallerKind {
    fn label(self) -> &'static str {
        match self {
            InstallerKind::Inno => "Inno Setup",
            InstallerKind::Nsis => "NSIS",
        }
    }
}

/// 判断拖入的 exe 是哪种安装包（Inno Setup / NSIS）。普通程序 exe 返回 None，走快捷方式。
/// 两种签名都出现时：NSIS 的强签名 "NullsoftInst"（安装数据头魔数）优先；
/// 只有泛签名 "Nullsoft" 时让位于 "Inno Setup"，避免 Inno 包内捎带字符串误判。
fn installer_kind(path: &Path) -> Option<InstallerKind> {
    if !path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false)
    {
        return None;
    }
    // 绿启自身内嵌了提取工具，签名串都在自己身上，拖自己进来按普通程序处理
    if let (Ok(me), Ok(target)) = (
        std::env::current_exe().and_then(|p| p.canonicalize()),
        path.canonicalize(),
    ) {
        if me == target {
            return None;
        }
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return None;
    };
    use std::io::Read;
    let mut buf = vec![0u8; 1 << 20];
    let mut tail: Vec<u8> = Vec::new();
    let (mut inno, mut nsis_strong, mut nsis_weak) = (false, false, false);
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let mut chunk = tail.clone();
                chunk.extend_from_slice(&buf[..n]);
                inno |= contains(&chunk, b"Inno Setup");
                nsis_strong |= contains(&chunk, b"NullsoftInst");
                nsis_weak |= contains(&chunk, b"Nullsoft");
                tail = chunk[chunk.len().saturating_sub(16)..].to_vec();
            }
            Err(_) => break,
        }
    }
    if nsis_strong {
        Some(InstallerKind::Nsis)
    } else if inno {
        Some(InstallerKind::Inno)
    } else if nsis_weak {
        Some(InstallerKind::Nsis)
    } else {
        None
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle)
}

fn sanitize_pkg(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "app".into()
    } else {
        trimmed
    }
}

/// 把安装包提取成便携包：apps/<包名>/app + manifest.toml。返回 (包名, 显示名)。
enum ImportMsg {
    Progress(String, Option<f32>),
    Done(Result<(String, String), String>),
}

fn import_installer(
    root: &Path,
    installer: &Path,
    tx: &std::sync::mpsc::Sender<ImportMsg>,
) -> Result<(String, String), String> {
    let progress = |text: &str, frac: Option<f32>| {
        let _ = tx.send(ImportMsg::Progress(text.to_string(), frac));
    };
    let stem = installer
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "app".into());
    let stem = short_name(&stem);
    let pkg = sanitize_pkg(&stem);
    let dest = root.join("apps").join(&pkg);
    if dest.join("app").exists() {
        return Ok((pkg, stem));
    }
    let kind = installer_kind(installer)
        .ok_or_else(|| "这个 exe 不是 Inno Setup / NSIS 安装包".to_string())?;
    let tools = root.join("data/tools");
    std::fs::create_dir_all(&tools).map_err(|e| e.to_string())?;
    let extract = dest.join("_extract");
    let _ = std::fs::remove_dir_all(&extract);
    std::fs::create_dir_all(&extract).map_err(|e| e.to_string())?;
    let app_dest = dest.join("app");
    match kind {
        InstallerKind::Inno => {
            // 进程内提取，不释放/启动外部提取工具：
            // 外部工具子进程会被软件安装控制策略拦截，绿启自己写文件则不会。
            progress("提取安装包…", None);
            extract_inno_in_process(installer, &app_dest, tx)?;
            let _ = std::fs::remove_dir_all(&extract);
        }
        InstallerKind::Nsis => {
            // 释放内嵌的官方 7-Zip（7z.exe + 7z.dll 必须同目录）到 data/tools
            let seven_zip = tools.join("7z.exe");
            release_tool(&seven_zip, SEVEN_ZIP_EXE)?;
            release_tool(&tools.join("7z.dll"), SEVEN_ZIP_DLL)?;
            release_tool(&tools.join("7-Zip-License.txt"), SEVEN_ZIP_LICENSE)?;
            progress("提取安装包…", Some(0.02));
            let code = run_7z_extract(&seven_zip, installer, &extract, tx, 0.02, 0.55)
                .map_err(|e| format!("提取工具启动失败：{e}"))?;
            // 7-Zip 退出码：0 成功，1 警告（个别文件有问题但主体已提取），>=2 致命错误
            let has_files = std::fs::read_dir(&extract)
                .map(|mut d| d.next().is_some())
                .unwrap_or(false);
            if !(code == 0 || (code == 1 && has_files)) {
                let _ = std::fs::remove_dir_all(&extract);
                return Err(format!(
                    "提取失败，这个 NSIS 安装包可能已损坏或加了壳（7-Zip 退出码 {code}）"
                ));
            }
            // electron-builder 打的 NSIS 包：真程序在 $PLUGINSDIR/app-64.7z 里，
            // 外层只有壳。先把内层压缩包解到根目录，再清理。
            let plugins = extract.join("$PLUGINSDIR");
            if let Ok(entries) = std::fs::read_dir(&plugins) {
                let mut payloads: Vec<(u64, PathBuf)> = entries
                    .flatten()
                    .filter(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .to_lowercase()
                            .ends_with(".7z")
                    })
                    .map(|e| {
                        (
                            e.metadata().map(|m| m.len()).unwrap_or(0),
                            e.path(),
                        )
                    })
                    .collect();
                payloads.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
                if let Some((_, payload)) = payloads.into_iter().next() {
                    log_line(&format!("nsis payload: {}", payload.display()));
                    progress("提取内层程序包…", Some(0.58));
                    let code =
                        run_7z_extract(&seven_zip, &payload, &extract, tx, 0.58, 0.95)
                            .map_err(|e| format!("内层压缩包提取失败：{e}"))?;
                    if code > 1 {
                        return Err(format!(
                            "内层压缩包提取失败（7-Zip 退出码 {code}）"
                        ));
                    }
                }
            }
            cleanup_nsis_extract(&extract);
            std::fs::rename(&extract, &app_dest).map_err(|e| e.to_string())?;
        }
    }
    // 主程序启发式：app 根目录下最大的 exe（排除卸载/更新程序）；
    // NSIS 提取结果主程序也可能在一层子目录里，根目录没有时再往下一层找。
    progress("查找主程序…", Some(0.97));
    let main_exe = find_main_exe_scored(&app_dest, &stem)
        .or_else(|| find_main_exe(&app_dest))
        .or_else(|| find_main_exe_one_level_down(&app_dest))
        .ok_or_else(|| {
            if kind == InstallerKind::Nsis {
                // NSIS 没找到主程序时清掉半成品，免得下次拖入被误判为已导入
                let _ = std::fs::remove_dir_all(&app_dest);
            }
            format!(
                "{} 安装包提取完成但没找到主程序 exe",
                kind.label()
            )
        })?;
    let working_dir = match main_exe.rsplit_once('/') {
        Some((sub, _)) => format!("app/{sub}"),
        None => "app".to_string(),
    };
    let manifest = format!(
        "[app]\nname = \"{stem}\"\nexecutable = \"app/{main_exe}\"\nworking_dir = \"{working_dir}\"\narguments = []\nsingle_instance = true\n\n[environment]\nAPPDATA = \"${{DATA}}/AppData/Roaming\"\nLOCALAPPDATA = \"${{DATA}}/AppData/Local\"\nTEMP = \"${{DATA}}/Temp\"\nTMP = \"${{DATA}}/Temp\"\n"
    );
    std::fs::write(dest.join("manifest.toml"), manifest).map_err(|e| e.to_string())?;
    log_line(&format!(
        "imported {stem} ({}) -> apps/{pkg} main={main_exe}",
        kind.label()
    ));
    Ok((pkg, stem))
}

/// 释放内嵌工具到 data/tools；已存在且大小一致就不重写（避免覆盖正在用的文件）。
fn release_tool(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let up_to_date = std::fs::metadata(path)
        .map(|m| m.len() == bytes.len() as u64)
        .unwrap_or(false);
    if !up_to_date {
        std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 清理 NSIS 提取杂项：插件临时目录、反编译脚本、根目录卸载程序。
/// 注意 $_23_ 这类变量目录里装的是真文件（实测 Notepad++ 的插件就在里面），不能删。
fn cleanup_nsis_extract(extract: &Path) {
    let _ = std::fs::remove_dir_all(extract.join("$PLUGINSDIR"));
    let _ = std::fs::remove_file(extract.join("[NSIS].nsi"));
    if let Ok(entries) = std::fs::read_dir(extract) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if entry.path().is_file()
                && name.ends_with(".exe")
                && (name.starts_with("uninstall") || name.starts_with("uninst"))
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// 主程序在一层子目录里时查找，返回 "子目录/主程序.exe" 相对路径。
fn find_main_exe_one_level_down(app_dir: &Path) -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    for entry in std::fs::read_dir(app_dir).ok()?.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let sub = entry.file_name().to_string_lossy().to_string();
        let sub_lower = sub.to_lowercase();
        if sub == "$PLUGINSDIR" || sub_lower.contains("updat") || sub_lower.contains("unins") {
            continue;
        }
        if let Some(exe) = find_main_exe(&entry.path()) {
            let size = std::fs::metadata(entry.path().join(&exe))
                .map(|m| m.len())
                .unwrap_or(0);
            if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
                best = Some((size, format!("{sub}/{exe}")));
            }
        }
    }
    best.map(|(_, n)| n)
}

fn find_main_exe(app_dir: &Path) -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    for entry in std::fs::read_dir(app_dir).ok()?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if !lower.ends_with(".exe")
            || lower.contains("unins")
            || lower.contains("uninstall")
            || lower.contains("update")
            || lower.contains("setup")
            || lower.contains("crash")
        {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
            best = Some((size, name));
        }
    }
    best.map(|(_, n)| n)
}


/// 用 inno crate 在进程内提取 Inno Setup 安装包到 app_dest。
fn extract_inno_in_process(
    installer: &Path,
    app_dest: &Path,
    tx: &std::sync::mpsc::Sender<ImportMsg>,
) -> Result<(), String> {
    use std::io::{Read, Write};
    let file = std::fs::File::open(installer).map_err(|e| e.to_string())?;
    let mut inno = inno::Inno::new(file)
        .map_err(|e| format!("解析安装包失败：{e}"))?;
    std::fs::create_dir_all(app_dest).map_err(|e| e.to_string())?;
    let mut stream = inno.streaming_files(|_| true);
    let mut count = 0usize;
    while let Some(item) = stream.next() {
        let (entry, mut reader) =
            item.map_err(|e| format!("提取失败：{e}"))?;
        let dest = entry
            .file()
            .normalized_destination()
            .unwrap_or_default()
            .replace('\\', "/");
        // normalized_destination 已去掉 {app} 前缀；其余 {xxx} 常量目录跳过
        if dest.is_empty() || dest.starts_with('{') {
            let mut sink = std::io::sink();
            let _ = std::io::copy(&mut reader, &mut sink);
            continue;
        }
        let target = app_dest.join(&dest);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 65536];
        loop {
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        count += 1;
        if count % 20 == 0 {
            let _ = tx.send(ImportMsg::Progress(
                format!("提取中… 已提取 {count} 个文件"),
                None,
            ));
        }
    }
    if count == 0 {
        return Err("提取失败：安装包里没有可提取的文件".into());
    }
    log_line(&format!("in-process extracted {count} files"));
    Ok(())
}


/// 安装包文件名太长时自动取短名：
/// workbuddy_v01.00.32 -> workbuddy
/// lceda-pro-windows-x64-4.1.140 -> lceda-pro
fn short_name(stem: &str) -> String {
    let mut name = stem.to_string();
    for suffix in [
        "-windows-x64", "-windows-x86", "-win64", "-win32", "-x64", "-x86",
        "_x64", "_x86", "-setup", "_setup", "-installer", "_installer",
        "-portable", "_portable",
    ] {
        if let Some(pos) = name.to_lowercase().find(suffix) {
            name.truncate(pos);
        }
    }
    // 去掉尾部版本号：_v01.00.32 / -4.1.140 / _1.2.3
    let bytes = name.as_bytes();
    let mut end = name.len();
    while end > 0 && (bytes[end - 1].is_ascii_digit() || bytes[end - 1] == b'.') {
        end -= 1;
    }
    if end < name.len() && end > 0 {
        let mut cut = end;
        if bytes[cut - 1] == b'v' || bytes[cut - 1] == b'V' {
            cut -= 1;
        }
        if cut > 0 && (bytes[cut - 1] == b'_' || bytes[cut - 1] == b'-') {
            name.truncate(cut - 1);
        }
    }
    let name = name.trim_matches(['-', '_', ' ']).to_string();
    if name.is_empty() {
        stem.to_string()
    } else {
        name
    }
}


/// 兜底：递归找主程序（最多 3 层），跳过插件/更新/卸载目录。
fn find_main_exe_recursive(dir: &Path, prefix: &str, depth: usize) -> Option<String> {
    if depth > 3 {
        return None;
    }
    let mut best: Option<(u64, String)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if entry.path().is_dir() {
            if name == "$PLUGINSDIR"
                || lower.contains("updat")
                || lower.contains("unins")
                || lower == "node_modules"
            {
                continue;
            }
            if let Some(found) = find_main_exe_recursive(&entry.path(), &rel, depth + 1) {
                let size = std::fs::metadata(dir.parent().unwrap_or(dir).join(&found))
                    .map(|m| m.len())
                    .unwrap_or(0);
                if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
                    best = Some((size, found));
                }
            }
        } else if lower.ends_with(".exe")
            && !lower.contains("unins")
            && !lower.contains("uninstall")
            && !lower.contains("update")
            && !lower.contains("setup")
            && !lower.contains("crash")
        {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
                best = Some((size, rel));
            }
        }
    }
    best.map(|(_, n)| n)
}


/// 全包打分找主程序：名字含应用名优先，其次体积。
/// WorkBuddy 这类包根目录是校验壳（WorkDaddy.exe），真程序在
/// versions/<版本>/WorkBuddy-app.exe，只看根目录会选错入口。
fn find_main_exe_scored(app_dir: &Path, stem: &str) -> Option<String> {
    fn norm(s: &str) -> String {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect()
    }
    let stem_norm = norm(stem);
    let mut candidates: Vec<(i64, String)> = Vec::new();
    fn walk(
        dir: &Path,
        prefix: &str,
        depth: usize,
        stem_norm: &str,
        out: &mut Vec<(i64, String)>,
    ) {
        if depth > 3 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if entry.path().is_dir() {
                if name == "$PLUGINSDIR"
                    || lower.contains("updat")
                    || lower.contains("unins")
                    || lower == "node_modules"
                    || lower == "locales"
                {
                    continue;
                }
                walk(&entry.path(), &rel, depth + 1, stem_norm, out);
            } else if lower.ends_with(".exe")
                && !lower.contains("unins")
                && !lower.contains("uninstall")
                && !lower.contains("update")
                && !lower.contains("setup")
                && !lower.contains("crash")
                && !lower.contains("repair")
            {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0) as i64;
                let name_norm = lower
                    .trim_end_matches(".exe")
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect::<String>();
                let mut score = size / 1024; // KB
                if !stem_norm.is_empty() && name_norm.contains(stem_norm) {
                    score += 10_000_000;
                }
                if lower.contains("-app.exe") {
                    score += 5_000_000;
                }
                // 根目录小壳程序（几百 KB）降权，真程序通常几十 MB 以上
                if depth == 0 && size < 2 * 1024 * 1024 {
                    score -= 8_000_000;
                }
                out.push((score, rel));
            }
        }
    }
    walk(app_dir, "", 0, &stem_norm, &mut candidates);
    candidates.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    candidates.into_iter().next().map(|(_, rel)| rel)
}


/// 给子进程加 CREATE_NO_WINDOW，避免弹出黑色控制台窗口。
fn no_window(mut cmd: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// 运行 7-Zip 提取并把百分比进度映射到 [base, end] 区间上报。
fn run_7z_extract(
    seven_zip: &Path,
    archive: &Path,
    out_dir: &Path,
    tx: &std::sync::mpsc::Sender<ImportMsg>,
    base: f32,
    end: f32,
) -> Result<i32, String> {
    use std::io::{BufRead, BufReader};
    let mut child = no_window(Command::new(seven_zip))
        .args([
            "x",
            "-y",
            "-bsp1",
            &format!("-o{}", out_dir.display()),
        ])
        .arg(archive)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            // 7-Zip 进度行形如 " 42% 123 - filename"
            let trimmed = line.trim_start();
            if let Some(pct) = trimmed.split('%').next() {
                if let Ok(p) = pct.trim().parse::<f32>() {
                    if (0.0..=100.0).contains(&p) {
                        let frac = base + (end - base) * (p / 100.0);
                        let _ = tx.send(ImportMsg::Progress(
                            "提取中…".into(),
                            Some(frac),
                        ));
                    }
                }
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    Ok(status.code().unwrap_or(-1))
}


#[cfg(windows)]
fn win32_is_visible(hwnd: &std::sync::atomic::AtomicIsize) -> bool {
    extern "system" {
        fn IsWindowVisible(hwnd: isize) -> i32;
    }
    let h = hwnd.load(std::sync::atomic::Ordering::SeqCst);
    h != 0 && unsafe { IsWindowVisible(h) != 0 }
}

#[cfg(windows)]
fn win32_show_window(hwnd: &std::sync::atomic::AtomicIsize) {
    extern "system" {
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }
    let h = hwnd.load(std::sync::atomic::Ordering::SeqCst);
    if h != 0 {
        unsafe {
            ShowWindow(h, 5); // SW_SHOW
            SetForegroundWindow(h);
        }
    }
}

/// 直接用 Win32 显隐窗口：egui 窗口隐藏后 update 不再被调用，
/// 靠它自己唤醒自己是唤不醒的，必须在事件回调里直接操作 HWND。
#[cfg(windows)]
fn win32_toggle_window(
    hwnd: &std::sync::atomic::AtomicIsize,
    edge_restore: &std::sync::Mutex<Option<(i32, i32)>>,
) {
    extern "system" {
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn SetWindowPos(
            hwnd: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    let h = hwnd.load(std::sync::atomic::Ordering::SeqCst);
    if h == 0 {
        return;
    }
    // 边沿隐藏状态：窗口还"可见"只是缩在边沿，托盘/快捷键应直接滑回原位，
    // 而不是再把它藏掉。
    let restore = edge_restore.lock().unwrap().take();
    unsafe {
        if let Some((x, y)) = restore {
            // SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW
            SetWindowPos(h, 0, x, y, 0, 0, 0x0001 | 0x0004 | 0x0040);
            SetForegroundWindow(h);
        } else if win32_is_visible(hwnd) {
            ShowWindow(h, 0); // SW_HIDE
        } else {
            ShowWindow(h, 5); // SW_SHOW
            SetForegroundWindow(h);
        }
    }
}


fn parse_version(v: &str) -> (u32, u32, u32) {
    let v = v.trim_start_matches('v');
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

/// 查 GitHub 最新 Release，返回 Some((版本, zip 下载地址)) 表示有新版。
fn fetch_latest_release() -> Result<Option<(String, String)>, String> {
    let output = no_window(Command::new("curl"))
        .args([
            "-sL",
            "-H",
            "Accept: application/vnd.github+json",
            "https://api.github.com/repos/pk250/green-launcher/releases/latest",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl 启动失败：{e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("解析失败：{e}"))?;
    let tag = json["tag_name"]
        .as_str()
        .ok_or("响应里没有 tag_name")?
        .to_string();
    if parse_version(&tag) <= parse_version(env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let url = json["assets"]
        .as_array()
        .and_then(|assets| {
            assets.iter().find_map(|a| {
                let name = a["name"].as_str()?;
                if name.ends_with(".zip") {
                    a["browser_download_url"].as_str().map(|s| s.to_string())
                } else {
                    None
                }
            })
        })
        .ok_or("Release 里没有 zip 附件")?;
    Ok(Some((tag, url)))
}

fn download_and_replace(root: &Path, url: &str) -> Result<(), String> {
    let tmp = root.join("data/update");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let zip = tmp.join("update.zip");
    let status = no_window(Command::new("curl"))
        .args(["-sL", "-o"])
        .arg(&zip)
        .arg(url)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("下载失败：{e}"))?;
    if !status.success() {
        return Err("下载失败".into());
    }
    // 用内嵌 7-Zip 解压
    let tools = root.join("data/tools");
    std::fs::create_dir_all(&tools).map_err(|e| e.to_string())?;
    let seven_zip = tools.join("7z.exe");
    release_tool(&seven_zip, SEVEN_ZIP_EXE)?;
    release_tool(&tools.join("7z.dll"), SEVEN_ZIP_DLL)?;
    let out = tmp.join("extracted");
    let status = no_window(Command::new(&seven_zip))
        .args(["x", "-y", &format!("-o{}", out.display())])
        .arg(&zip)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("解压更新包失败".into());
    }
    // 在解压结果里找 launcher.exe
    fn find_exe(dir: &Path) -> Option<PathBuf> {
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = find_exe(&path) {
                    return Some(found);
                }
            } else if entry.file_name().to_string_lossy() == "launcher.exe" {
                return Some(path);
            }
        }
        None
    }
    let new_exe = find_exe(&out).ok_or("更新包里没有 launcher.exe")?;
    let current = root.join("launcher.exe");
    let old = root.join("launcher.old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&current, &old).map_err(|e| format!("备份旧版失败：{e}"))?;
    if let Err(e) = std::fs::copy(&new_exe, &current) {
        let _ = std::fs::rename(&old, &current);
        return Err(format!("替换失败已回滚：{e}"));
    }
    Ok(())
}
