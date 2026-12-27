use super::{SampleError, workspace::SampleWorkspace};

pub(crate) fn fill(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.lane("SHOP", "Web shop", "The shop that customers see.")
}
