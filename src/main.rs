#![windows_subsystem = "windows"]
mod files;
mod net;
mod retro;
#[cfg(test)]
mod tests;
mod ui;
use eframe::egui;
fn main() {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820., 720.])
            .with_min_inner_size([680., 490.])
            .with_icon(retro::icon()),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(
        "PairSync",
        opts,
        Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx)))),
    ) {
        rfd::MessageDialog::new()
            .set_title("PairSync")
            .set_description(e.to_string())
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
