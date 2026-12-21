use eframe::egui;

struct App;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("MP3 Player");
            ui.label("Hello, MP3 Player!");
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();

    eframe::run_native(
        "MP3 Player",
        options,
        Box::new(|_cc| Ok(Box::new(App) as Box<dyn eframe::App>)),
    )
}
