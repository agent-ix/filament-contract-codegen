//! FCD package-document intake shared by the FSL replay adapters.

use filament_exact::{Bounds, StorageBudget};
use fsl_model_intake::ModelPackageInput;
use fsl_model_intake::ReadFailure;
use fsl_semantics_model::model::normalize::ModelRefusal;

pub fn package_input<'a>(
    documents: impl IntoIterator<Item = &'a [u8]>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<ModelPackageInput, ReadFailure<ModelRefusal>> {
    fsl_model_intake::package_input_from_documents(documents, bounds, storage)
}
