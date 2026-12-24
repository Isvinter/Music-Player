mod app;
mod columns;
mod equalizer_panel;
mod heading;
mod playlist_panel;
mod radio_panel;
mod settings_panel;
mod theme;
mod transport;
mod visualizer;

fn main() -> eframe::Result {
    let mut options = eframe::NativeOptions::default();
    options.viewport = options
        .viewport
        .with_app_id("mp3_player")
        .with_inner_size([1150.0, 800.0])
        .with_min_inner_size([720.0, 480.0])
        .with_resizable(true);

    eframe::run_native(
        "MP3 Player",
        options,
        Box::new(|cc| {
            app::apply_theme(&cc.egui_ctx);
            Ok(Box::new(app::App::new()) as Box<dyn eframe::App>)
        }),
    )
}
