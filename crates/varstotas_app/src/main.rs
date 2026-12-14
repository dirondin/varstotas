//! Varstotas application entry point. Owner: `shell` agent (tools/ and inference/ — `tools` agent).

// Release builds on Windows: GUI subsystem, no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod animation;
mod app;
mod appimage;
mod applog;
mod autosave;
mod axes;
mod bridge;
mod bridge_ops;
mod clipboard;
mod debug_capture;
#[cfg(test)]
mod demo;
mod document;
mod downloads;
mod download_progress;
mod file_ops;
mod file_dialog;
mod files;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the web build has no GPU probe
mod gpu;
mod inference;
mod keymap;
mod layout;
mod nav;
mod mat_plugins;
mod online_models;
mod online_mats;
mod pbr;
mod shader_help;
mod shaders;
mod overlay;
mod desktop;
mod paths;
mod panes;
mod plugins;
mod scene_builder;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // no command line in the web build
mod startup;
mod task;
mod templates;
mod text3d;
mod textures;
mod thumbs;
mod pointer;
mod touch;
mod vector_export;
mod tools;
mod ui;
mod viewport;
#[cfg(target_arch = "wasm32")]
mod web;

// Repository examples; available on GitHub once the project is pushed.
/// The home page: the source repository (Help → About).
const HOMEPAGE_URL: &str = "https://github.com/dirondin/varstotas";
/// The copyright line (Help → About), as in LICENSE.
const COPYRIGHT: &str = "© 2026 Michail Palubisak";
const EXAMPLES_URL: &str = "https://github.com/dirondin/varstotas/tree/master/examples";
const ISSUES_URL: &str = "https://github.com/dirondin/varstotas/issues/new";
const APP_NAME: &str = "Varstotas"; // i18n-ignore
const BUILD: &str = env!("VARSTOTAS_BUILD"); // CI run number; empty in local builds
const COMMIT: &str = env!("VARSTOTAS_COMMIT");
/// The web version's beta (the master branch's nightly build at beta/app/, `scripts/build-web.sh
/// --beta`): its preferences and data folder are its own, apart from the release's on the same site.
const BETA: bool = option_env!("VARSTOTAS_BETA").is_some();

/// `0.1.0 (build 42, 4cc73e5)`; local builds: `0.1.0 (dev, 4cc73e5)`. For `--version`,
/// the bridge and reports — not translated.
fn version_full() -> String {
    let build = if BUILD.is_empty() { "dev".to_string() } else { format!("build {BUILD}") }; // i18n-ignore
    match COMMIT {
        "" => format!("{} ({build})", env!("CARGO_PKG_VERSION")),
        c => format!("{} ({build}, {c})", env!("CARGO_PKG_VERSION")),
    }
}

/// The build line under the version in About and Report a Problem.
fn build_line() -> String {
    let commit = if COMMIT.is_empty() { "—" } else { COMMIT };
    if BUILD.is_empty() {
        varstotas_i18n::tr!("dialog-about-dev-build", commit = commit)
    } else {
        varstotas_i18n::tr!("dialog-about-build", build = BUILD, commit = commit)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 2 && args[0] == "--probe-gpu" {
        gpu::probe_main(&args[1].to_string_lossy());
    }
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{}", startup::usage());
        return Ok(());
    }
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-V") {
        println!("{APP_NAME} {}", version_full());
        return Ok(());
    }
    let startup_document = startup::document(args).unwrap_or_else(|error| {
        eprintln!("{error}\n{}", startup::usage());
        std::process::exit(2);
    }).map(|path| path.canonicalize().unwrap_or(path));
    // Winit's native macOS menu uses NSProcessInfo, which otherwise inherits the
    // lowercase executable name when launching a development build outside an .app.
    #[cfg(target_os = "macos")]
    objc2_foundation::NSProcessInfo::processInfo()
        .setProcessName(&objc2_foundation::NSString::from_str(APP_NAME));
    applog::init();
    // no window can be shown: say so instead of a graphics error (before gpu.json is touched);
    // VARSTOTAS_TRY_WINDOW=1 tries anyway (the tests of the window-failure message)
    if !gpu::has_desktop() && std::env::var_os("VARSTOTAS_TRY_WINDOW").is_none() {
        log::error!("{}", varstotas_i18n::tr!("app-no-desktop"));
        std::process::exit(1);
    }
    window_failure_hook();
    gpu::wait_for_restart();
    if let Some(d) = paths::data_dir() {
        varstotas_i18n::set_data_dir(&paths::display(&d));
    }
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        // the graphics API that works here (see gpu.rs)
        if let Some(backends) = gpu::choose() {
            setup.instance_descriptor.backends = backends;
            // OpenGL: the driver's errors into the log (KHR_debug; wgpu assumes what OpenGL ES
            // promises and a driver may not have it). Costs nothing while there are none; the
            // validation layers of the other APIs are not installed for users, and slow.
            if backends == egui_wgpu::wgpu::Backends::GL {
                setup.instance_descriptor.flags |= egui_wgpu::wgpu::InstanceFlags::VALIDATION;
            }
        }
        // Ray queries (hardware / driver ray tracing) for the path tracer, where there are any.
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            use egui_wgpu::wgpu;
            let mut d = base(adapter);
            // OpenGL (no Vulkan driver: some VMs, a Flatpak whose Mesa does not drive the GPU):
            // egui asks for WebGL2's limits, whose 16 KB uniform buffers cannot hold the PBR
            // material table (32 KB); ask for what the driver has instead.
            if adapter.get_info().backend == wgpu::Backend::Gl {
                d.required_limits = adapter.limits();
            }
            // not on a software adapter (llvmpipe, WARP): llvmpipe's ray queries crashed in the
            // path tracer (Mesa 25.2 on aarch64); the path tracer then uses its compute fallback
            if adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
                && adapter.get_info().device_type != wgpu::DeviceType::Cpu
                && std::env::var_os("VARSTOTAS_NO_RAY_QUERY").is_none()
            {
                d.required_features |= wgpu::Features::EXPERIMENTAL_RAY_QUERY;
                let have = adapter.limits();
                d.required_limits.max_blas_primitive_count = have.max_blas_primitive_count;
                d.required_limits.max_blas_geometry_count = have.max_blas_geometry_count;
                d.required_limits.max_tlas_instance_count = have.max_tlas_instance_count;
                d.required_limits.max_acceleration_structures_per_shader_stage = have.max_acceleration_structures_per_shader_stage.min(4);
                d.required_limits.max_buffers_and_acceleration_structures_per_shader_stage =
                    d.required_limits.max_buffers_and_acceleration_structures_per_shader_stage.max(have.max_buffers_and_acceleration_structures_per_shader_stage.min(64));
                // SAFETY: only the path tracer uses the experimental feature (ray queries in
                // its own shader module); the rest of the renderer does not depend on it.
                d.experimental_features = unsafe { wgpu::ExperimentalFeatures::enabled() };
            }
            d
        });
    }
    if std::env::var_os("VARSTOTAS_SCRIPT").is_some() {
        // Scripted runs must not stall when the window is hidden or on another desktop:
        // with vsync macOS stops handing out frames to an occluded window.
        wgpu_options.surface.present_mode = egui_wgpu::wgpu::PresentMode::AutoNoVsync;
    }
    // Scripted runs stay in the background (the harness feeds its own input and fakes the
    // window focus): the window opens inactive, on macOS the app is not activated and has no
    // Dock icon; the window keeps its normal level. VARSTOTAS_FOREGROUND=1 activates the window
    // and keeps it on top, as a script that records a video does.
    let background = std::env::var_os("VARSTOTAS_SCRIPT").is_some() && std::env::var_os("VARSTOTAS_FOREGROUND").is_none();
    let script_scale = debug_capture::script_scale();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            // Wayland / X11: matches varstotas.desktop (taskbar icon and grouping); the Flatpak
            // build sets its application ID, the name of its .desktop file
            .with_app_id(option_env!("VARSTOTAS_APP_ID").unwrap_or("varstotas")) // i18n-ignore
            .with_icon(app_icon())
            .with_inner_size([1400.0 * script_scale, 900.0 * script_scale])
            // a script may make it a phone's (`window`)
            .with_min_inner_size(if std::env::var_os("VARSTOTAS_SCRIPT").is_some() { [360.0 * script_scale, 500.0 * script_scale] } else { [800.0, 500.0] })
            .with_active(!background),
        wgpu_options,
        // scripted runs open at the default size, whatever size the window was last left at
        persist_window: std::env::var_os("VARSTOTAS_SCRIPT").is_none(),
        // VARSTOTAS_DATA_DIR (the tests) also holds the preferences and window state: on
        // Windows eframe's own folder is the user's roaming AppData whatever the environment says
        persistence_path: std::env::var_os("VARSTOTAS_DATA_DIR").filter(|d| !d.is_empty()).map(|d| std::path::PathBuf::from(d).join("app.ron")),
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    if background {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activation_policy(ActivationPolicy::Accessory).with_activate_ignoring_other_apps(false);
        }));
    }
    let result = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::VarstotasApp::new(cc, startup_document)))),
    );
    if let Err(e) = &result
        && std::env::var_os("VARSTOTAS_SCRIPT").is_none()
    {
        start_failed(&e.to_string());
    }
    result
}

/// The web build starts from the page (`web.rs`).
#[cfg(target_arch = "wasm32")]
fn main() {}

/// A start that fails before there is a window (no usable graphics adapter: a virtual machine
/// without 3D acceleration, Windows Sandbox, a broken driver). The Windows build has no console
/// and a desktop launcher shows none either, so the reason goes into a message box.
#[cfg(not(target_arch = "wasm32"))]
/// A graphics API that cannot draw into the window fails in `Surface::configure`, where wgpu
/// panics before the app's own error handler is set: the start-failure message instead, exit 1
/// (and the next start tries another API, see gpu.rs).
fn window_failure_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let text = payload.downcast_ref::<String>().map(String::as_str).or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or_default();
        if text.contains("Surface::configure") && std::env::var_os("VARSTOTAS_SCRIPT").is_none() {
            start_failed(&text.split_whitespace().collect::<Vec<_>>().join(" "));
            std::process::exit(1);
        }
        previous(info);
    }));
}

#[cfg(not(target_arch = "wasm32"))]
fn start_failed(error: &str) {
    log::error!("start failed: {error}");
    // earlier errors that may explain it (this one is in the log twice already)
    let mut details = error.to_string();
    for e in applog::recent(4).iter().filter(|e| !e.text.contains(error)) {
        details.push('\n');
        details.push_str(&e.text);
    }
    // a dialog with no desktop would wait, unseen, for ever
    if !gpu::has_desktop() {
        return;
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(varstotas_i18n::tr!("app-start-failed-title"))
        .set_description(varstotas_i18n::tr!("app-start-failed", error = details))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// The window / Dock icon (`assets/icon.png`, drawn by scripts/make_icon.py).
#[cfg(not(target_arch = "wasm32"))]
fn app_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).map(|i| i.to_rgba8()).unwrap_or_default();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}
