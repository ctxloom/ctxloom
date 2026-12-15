//! The edge's failure widening: every arm a refusal-free failure can take survives as itself.

use angzarr_embedded::{KernelError, Malformed};

use super::*;

/// A kernel failure keeps its error through the widening.
#[test]
fn widen_keeps_a_kernel_failure() {
    let kernel = KernelError::Malformed(Malformed::NoCover);
    let widened = widen(Failure::Kernel(kernel.clone()));
    assert_eq!(widened, Failure::<Rejected>::Kernel(kernel));
}
