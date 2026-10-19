#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
fn main() -> std::process::ExitCode {
    qybit_gui::run(qy_codecs_lite_desktop::LiteFormats)
}
