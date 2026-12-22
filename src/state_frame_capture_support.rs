//! Default-off downstream access to the same native frame recipe used by TC-035.

#[path = "../tests/state_frame_support/model.rs"]
#[allow(dead_code)]
mod model;
#[path = "../tests/state_frame_support/native_twin.rs"]
#[allow(dead_code)]
mod native_twin;
#[path = "../tests/state_frame_support/capture.rs"]
mod recipe;
#[path = "../tests/state_frame_support/subject.rs"]
#[allow(dead_code)]
mod subject;

pub use recipe::{
    NativeFrameCaptureError, NativeFramePair, compiled_source, forbidden_harness, forbidden_pair,
    permitted_pair, playback_state, subject_source,
};
