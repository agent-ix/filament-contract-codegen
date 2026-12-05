//! FCD package-document intake shared by the FSL replay adapters.

use fsl_model_intake::{ModelPackageInput, ModelRefusal};

pub(crate) fn package_input<'a>(
    documents: impl IntoIterator<Item = &'a [u8]>,
) -> Result<ModelPackageInput, ModelRefusal> {
    fsl_model_intake::package_input_from_documents(documents)
}
