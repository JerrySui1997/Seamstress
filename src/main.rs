use texture_workshop::app::Workbench;
fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(result) = texture_workshop::cli::run(&args) {
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let value = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .map(std::path::PathBuf::from)
    };
    let workspace = value("--workspace")
        .unwrap_or(std::env::current_dir().map_err(|e| eframe::Error::AppCreation(e.into()))?);
    let session =
        value("--session").unwrap_or_else(|| workspace.join("texture-workshop-session.json"));
    let mut app = Workbench::demo().map_err(|error| eframe::Error::AppCreation(error.into()))?;
    app.exit_after_screenshot = args.iter().any(|a| a == "--close-after-capture");
    if let Some(path) = value("--screenshot") {
        app.screenshot_path = Some(path);
        app.exit_after_screenshot = true;
    }
    let image_path = value("--image").or_else(|| {
        args.first()
            .filter(|a| !a.starts_with("--"))
            .map(std::path::PathBuf::from)
    });
    if let Err(error) = texture_workshop::settings::AppPaths::discover()
        .and_then(|paths| app.configure_settings(paths, app.exit_after_screenshot))
    {
        app.show_preferences_warning(format!("User settings unavailable: {error}"));
    }
    if let Some(path) = image_path {
        app.import_file(path)
            .map_err(|e| eframe::Error::AppCreation(e.into()))?;
        app.suppress_startup_recovery();
    } else if let Err(error) = app.restore_startup_project() {
        app.show_preferences_warning(format!("Could not reopen last project: {error}"));
    }
    app.start_bridge(&workspace, &session)
        .map_err(|e| eframe::Error::AppCreation(e.into()))?;
    eprintln!("Seamstress agent session: {}", session.display());
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            // Keep the existing framework app identity across the title change.
            .with_app_id("Texture Workshop")
            .with_inner_size([1560., 960.])
            .with_min_inner_size([1150., 760.]),
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        let defaults = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut descriptor = defaults(adapter);
            descriptor.required_limits = texture_workshop::gpu::material_limits(
                descriptor.required_limits,
                &adapter.limits(),
            );
            descriptor
        });
    }
    eframe::run_native(
        "Seamstress",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.style_mut(|style| {
                style.spacing.item_spacing = eframe::egui::vec2(7., 6.);
                style.spacing.button_padding = eframe::egui::vec2(9., 5.);
            });
            app.initialize_wgpu(cc.wgpu_render_state.as_ref());
            Ok(Box::new(app))
        }),
    )
}
