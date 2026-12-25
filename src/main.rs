mod app;
mod bio;
mod labels;
mod ui;

fn main() {
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    ui::run();
}
