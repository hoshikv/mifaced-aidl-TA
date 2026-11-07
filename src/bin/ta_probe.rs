use mifaced::{loge, logi, logw};

fn main() {
    logi!("ta_probe start");
    if !mifaced::unlock::init() {
        loge!("ta_probe init failed");
        return;
    }
    logi!("ta_probe init ok");
    let active = mifaced::unlock::set_active_user(8, 0);
    logi!("ta_probe set_active_user={active} secure={}", mifaced::unlock::is_secure_camera());

    match mifaced::unlock::generate_challenge() {
        Some(challenge) => {
            logi!("ta_probe challenge={challenge}");
            let revoked = mifaced::unlock::revoke_challenge(challenge);
            logi!("ta_probe revoke={revoked}");
        }
        None => logw!("ta_probe generate_challenge failed"),
    }

    let features = mifaced::unlock::get_features();
    logi!("ta_probe features={features:?}");
    logi!(
        "ta_probe enrolled={} authenticator={}",
        mifaced::unlock::enrolled_faces(),
        mifaced::unlock::authenticator_id()
    );
}
