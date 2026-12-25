//! Cutting a batch into dispatches that a device accepts.

use crate::adapter::AdapterLimits;
use crate::error::{GpuError, GpuResult};
use crate::shader::WORKGROUP_SIZE;

/// Bytes of one matrix entry in either format.
const ENTRY_BYTES: u64 = 8;

/// Caps of our own, on top of those of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Budget {
    /// Bytes of matrices and right-hand sides.
    pub(super) bytes: u64,
    /// Multiply-subtract steps.
    pub(super) operations: u64,
}

/// How many systems of `size` unknowns fit one dispatch.
pub(super) fn members_per_dispatch(
    size: usize,
    limits: &AdapterLimits,
    budget: Budget,
) -> GpuResult<usize> {
    let too_large = |limit: &str| GpuError::TooLarge { size, limit: limit.to_owned() };
    let n = u64::from(u32::try_from(size).map_err(|_| too_large("32-bit indices"))?);
    let entries = n * (n + 1);
    let bytes = entries.checked_mul(ENTRY_BYTES).ok_or_else(|| too_large("64-bit sizes"))?;
    // A third of n³ to eliminate, and n² for the right-hand side and the substitution.
    let operations = (u128::from(n).pow(3) / 3 + u128::from(n).pow(2)).max(1);
    let operations = u64::try_from(operations).unwrap_or(u64::MAX);
    let groups = u64::from(limits.workgroups_per_dimension);
    let caps = [
        (limits.buffer_size / bytes, "the largest buffer of the device"),
        (limits.storage_binding_size / bytes, "the largest storage binding of the device"),
        (u64::from(u32::MAX) / entries, "32-bit indices"),
        (groups * u64::from(WORKGROUP_SIZE), "the workgroups of one dispatch"),
        (budget.bytes / bytes, "`max_bytes_per_dispatch`"),
        (budget.operations / operations, "`max_operations_per_dispatch`"),
    ];
    let mut members = u64::MAX;
    for (cap, name) in caps {
        if cap == 0 {
            return Err(too_large(name));
        }
        members = members.min(cap);
    }
    Ok(usize::try_from(members).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: AdapterLimits = AdapterLimits {
        buffer_size: 1 << 28,
        storage_binding_size: 1 << 27,
        workgroups_per_dimension: 65_535,
        invocations_per_workgroup: 256,
    };
    const UNLIMITED: Budget = Budget { bytes: u64::MAX, operations: u64::MAX };

    #[test]
    fn each_limit_binds_when_it_is_the_smallest() {
        // 8 unknowns: 72 entries, 576 bytes, 234 operations.
        let members = |limits, budget| members_per_dispatch(8, &limits, budget).unwrap();
        assert_eq!(members(LIMITS, UNLIMITED), (1 << 27) / 576);
        let small_buffer = AdapterLimits { buffer_size: 5760, ..LIMITS };
        assert_eq!(members(small_buffer, UNLIMITED), 10);
        let few_groups = AdapterLimits { workgroups_per_dimension: 3, ..LIMITS };
        assert_eq!(members(few_groups, UNLIMITED), 192);
        assert_eq!(members(LIMITS, Budget { bytes: 576 * 5 + 575, ..UNLIMITED }), 5);
        assert_eq!(members(LIMITS, Budget { operations: 234 * 7, ..UNLIMITED }), 7);
        let huge = AdapterLimits {
            buffer_size: u64::MAX,
            storage_binding_size: u64::MAX,
            workgroups_per_dimension: u32::MAX,
            ..LIMITS
        };
        assert_eq!(members(huge, UNLIMITED), u32::MAX as usize / 72);
    }

    #[test]
    fn a_system_that_cannot_fit_names_the_limit() {
        let tiny = AdapterLimits { storage_binding_size: 575, ..LIMITS };
        let error = members_per_dispatch(8, &tiny, UNLIMITED).unwrap_err();
        assert!(error.to_string().contains("storage binding"), "{error}");
        for size in [1 << 20, u32::MAX as usize, usize::MAX] {
            assert!(members_per_dispatch(size, &LIMITS, UNLIMITED).is_err());
        }
    }
}
