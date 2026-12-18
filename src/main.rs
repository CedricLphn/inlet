mod app_delegate;
mod audio;
mod capture;
mod controls;
mod model;
mod overlay;
mod prefs;
mod preview_view;
mod theme;

fn main() {
    if std::env::var("INLET_LIST").is_ok() {
        for device in capture::list_video_devices() {
            println!("{} ({})", device.name, device.unique_id);
            if let Some(found) = capture::find_video_device(&device.unique_id) {
                for format in capture::list_formats(&found) {
                    println!("   {}", model::format_label(&format.info));
                }
            }
        }
        println!("--- audio inputs ---");
        for device in audio::list_audio_inputs() {
            println!("{} ({})", device.name, device.id);
        }
        return;
    }

    if let Ok(id) = std::env::var("INLET_AUDIO_TEST") {
        match audio::AudioEngine::open(&id) {
            Ok(mut engine) => {
                engine.set_muted(true);
                println!("audio session running (muted)");
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            Err(error) => println!("audio session failed: {error}"),
        }
        return;
    }

    app_delegate::run();
}
