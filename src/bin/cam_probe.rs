use mifaced::{logi, logw};

fn main() {
    logi!("cam_probe start secure");
    match mifaced::camera::Camera::open(true) {
        Ok(_camera) => {
            logi!("cam_probe opened");
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        Err(code) => logw!("cam_probe failed: {code}"),
    }
    logi!("cam_probe end");
}
