//! Default-off downstream access to the same native frame recipe used by TC-035.

#[path = "../state_frame_support/model.rs"]
#[allow(dead_code)]
mod model;
#[path = "../state_frame_support/native_twin.rs"]
#[allow(dead_code)]
mod native_twin;
#[path = "../state_frame_support/capture.rs"]
mod recipe;
#[path = "../state_frame_support/subject.rs"]
#[allow(dead_code)]
mod subject;

pub use recipe::{
    compiled_source, forbidden_harness, forbidden_pair, permitted_pair, playback_state,
    subject_source, NativeFrameCaptureError, NativeFramePair,
};
