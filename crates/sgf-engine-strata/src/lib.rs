//! Safe, metadata-only observations of Strata conversation checkpoints.
//!
//! The adapter never owns or dereferences Strata buffers. It accepts copied
//! descriptors from the runtime owner and exposes only complete, inactive,
//! unpinned checkpoint groups as APP advisory candidates.

/// Source revision used to audit the native checkpoint/KV descriptor fields.
pub const STRATA_SOURCE_REVISION: &str = "498e83443241ed51e7054ce5c89dcd90406aa10f";

const MAX_STAGES: u32 = 64;
const MAX_LAYERS: usize = 4096;

/// A copied description of one layer's native conversation-KV allocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayerKvObservation {
    /// Model layer index in the owning runtime.
    pub layer_index: u32,
    /// Native Strata format identifier; kept opaque to avoid guessing enum values.
    pub format: i32,
    /// Number of KV cells captured by this layer.
    pub cells: u64,
    /// Number of KV heads.
    pub heads: u32,
    /// Width of one head.
    pub head_dim: u32,
    /// Native page size, in tokens.
    pub page_size: u32,
    /// Number of completed pooled/indexer rows, when applicable.
    pub pooled_rows: u64,
    /// Indexer dimension, when applicable.
    pub index_dim: u32,
    /// Opaque device-copy tag; zero means no tagged device copy.
    pub device_tag: u64,
    /// True while the native owner still has an asynchronous copy in flight.
    pub pending_copy: bool,
}

/// A copied description of one stage of a parked Strata checkpoint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckpointStageObservation {
    /// Runtime generation; changes invalidate all previous observations.
    pub runtime_generation: u64,
    /// Monotonic event sequence supplied by the runtime owner.
    pub sequence: u64,
    /// Opaque checkpoint identity supplied by Strata.
    pub checkpoint_key: u64,
    /// Opaque session identity supplied by the caller/runtime.
    pub session_key: u64,
    /// Original captured prompt extent.
    pub captured_tokens: u64,
    /// Earliest token extent that remains unchanged after later rewrites.
    pub unchanged_tokens: u64,
    /// Shared-prefix pin; pinned checkpoints are never APP candidates.
    pub pinned: bool,
    /// Whether this checkpoint is parked and inactive.
    pub parked: bool,
    /// Zero-based stage index.
    pub stage_index: u32,
    /// Number of stages that make up this checkpoint.
    pub stage_count: u32,
    /// True while the native owner is copying the parked image K/V state.
    pub pending_image_copy: bool,
    /// True while the native owner is copying the live checkpoint state.
    pub pending_live_checkpoint_copy: bool,
    /// Optional loop-execution compatibility key.
    pub loop_key: Option<u64>,
    /// Per-layer K/V metadata copied from the native owner.
    pub layers: Vec<LayerKvObservation>,
}

impl CheckpointStageObservation {
    /// Validate the copied metadata without accessing native memory.
    pub fn validate(&self) -> Result<(), AdapterError> {
        if self.runtime_generation == 0
            || self.sequence == 0
            || self.checkpoint_key == 0
            || self.session_key == 0
        {
            return Err(AdapterError::ZeroIdentity);
        }
        if self.unchanged_tokens > self.captured_tokens {
            return Err(AdapterError::InvalidPrefixExtent);
        }
        if self.stage_count == 0
            || self.stage_count > MAX_STAGES
            || self.stage_index >= self.stage_count
        {
            return Err(AdapterError::InvalidStage);
        }
        if self.layers.is_empty() {
            return Err(AdapterError::NoKvLayers);
        }
        if self.layers.len() > MAX_LAYERS {
            return Err(AdapterError::TooManyLayers);
        }
        for (i, layer) in self.layers.iter().enumerate() {
            if layer.cells == 0 || layer.heads == 0 || layer.head_dim == 0 || layer.page_size == 0 {
                return Err(AdapterError::InvalidLayerGeometry(layer.layer_index));
            }
            if self.layers[..i]
                .iter()
                .any(|previous| previous.layer_index == layer.layer_index)
            {
                return Err(AdapterError::DuplicateLayer(layer.layer_index));
            }
        }
        Ok(())
    }

    /// Whether this stage still has an asynchronous native copy in flight.
    pub fn has_pending_copy(&self) -> bool {
        self.pending_image_copy
            || self.pending_live_checkpoint_copy
            || self.layers.iter().any(|layer| layer.pending_copy)
    }
}

/// A complete checkpoint group spanning all native layer-split stages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckpointGroup {
    stages: Vec<CheckpointStageObservation>,
}

/// A non-owning APP hint. It is not a physical replica handle or release token.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppCheckpointCandidate {
    pub runtime_generation: u64,
    pub sequence: u64,
    pub checkpoint_key: u64,
    pub session_key: u64,
    pub captured_tokens: u64,
    pub unchanged_tokens: u64,
    pub stage_count: u32,
    pub layer_count: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdapterError {
    ZeroIdentity,
    InvalidPrefixExtent,
    InvalidStage,
    IncompleteStageGroup,
    InconsistentStageGroup,
    DuplicateStage(u32),
    NoKvLayers,
    DuplicateLayer(u32),
    InvalidLayerGeometry(u32),
    TooManyLayers,
}

impl CheckpointGroup {
    /// Construct a complete, internally consistent stage group.
    pub fn new(stages: Vec<CheckpointStageObservation>) -> Result<Self, AdapterError> {
        let first = stages.first().ok_or(AdapterError::IncompleteStageGroup)?;
        for stage in &stages {
            stage.validate()?;
            if stage.runtime_generation != first.runtime_generation
                || stage.sequence != first.sequence
                || stage.checkpoint_key != first.checkpoint_key
                || stage.session_key != first.session_key
                || stage.captured_tokens != first.captured_tokens
                || stage.unchanged_tokens != first.unchanged_tokens
                || stage.pinned != first.pinned
                || stage.parked != first.parked
                || stage.stage_count != first.stage_count
                || stage.loop_key != first.loop_key
            {
                return Err(AdapterError::InconsistentStageGroup);
            }
        }
        if stages.len() != first.stage_count as usize {
            return Err(AdapterError::IncompleteStageGroup);
        }
        let mut stage_seen = vec![false; first.stage_count as usize];
        let mut layer_ids = Vec::new();
        for stage in &stages {
            let index = stage.stage_index as usize;
            if stage_seen[index] {
                return Err(AdapterError::DuplicateStage(stage.stage_index));
            }
            stage_seen[index] = true;
            for layer in &stage.layers {
                if layer_ids.contains(&layer.layer_index) {
                    return Err(AdapterError::DuplicateLayer(layer.layer_index));
                }
                if layer_ids.len() >= MAX_LAYERS {
                    return Err(AdapterError::TooManyLayers);
                }
                layer_ids.push(layer.layer_index);
            }
        }
        if stage_seen.iter().any(|seen| !seen) {
            return Err(AdapterError::IncompleteStageGroup);
        }
        Ok(Self { stages })
    }

    /// Return an advisory candidate only when every native lifetime gate is clear.
    ///
    /// The caller must still ask Strata's cache owner to perform any eviction.
    /// This method never releases checkpoint memory or creates CoRE replicas.
    pub fn app_candidate(&self) -> Option<AppCheckpointCandidate> {
        let first = self.stages.first()?;
        if !first.parked
            || first.pinned
            || self
                .stages
                .iter()
                .any(CheckpointStageObservation::has_pending_copy)
        {
            return None;
        }
        Some(AppCheckpointCandidate {
            runtime_generation: first.runtime_generation,
            sequence: first.sequence,
            checkpoint_key: first.checkpoint_key,
            session_key: first.session_key,
            captured_tokens: first.captured_tokens,
            unchanged_tokens: first.unchanged_tokens,
            stage_count: first.stage_count,
            layer_count: self.stages.iter().map(|stage| stage.layers.len()).sum(),
        })
    }

    /// Number of native stages in this atomic checkpoint group.
    pub fn stage_count(&self) -> usize {
        self.stages.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(layer_index: u32) -> LayerKvObservation {
        LayerKvObservation {
            layer_index,
            format: 1,
            cells: 128,
            heads: 8,
            head_dim: 128,
            page_size: 16,
            pooled_rows: 0,
            index_dim: 0,
            device_tag: 0,
            pending_copy: false,
        }
    }

    fn stage(stage_index: u32, layer_index: u32) -> CheckpointStageObservation {
        CheckpointStageObservation {
            runtime_generation: 3,
            sequence: 17,
            checkpoint_key: 91,
            session_key: 42,
            captured_tokens: 1024,
            unchanged_tokens: 768,
            pinned: false,
            parked: true,
            stage_index,
            stage_count: 2,
            pending_image_copy: false,
            pending_live_checkpoint_copy: false,
            loop_key: None,
            layers: vec![layer(layer_index)],
        }
    }

    #[test]
    fn complete_parked_unpinned_group_is_only_an_advisory_candidate() {
        let group = CheckpointGroup::new(vec![stage(1, 8), stage(0, 0)]).unwrap();
        let candidate = group.app_candidate().unwrap();
        assert_eq!(candidate.checkpoint_key, 91);
        assert_eq!(candidate.unchanged_tokens, 768);
        assert_eq!(candidate.stage_count, 2);
        assert_eq!(candidate.layer_count, 2);
    }

    #[test]
    fn pinned_or_active_checkpoint_is_not_an_app_candidate() {
        let mut pinned = stage(0, 0);
        pinned.stage_count = 1;
        pinned.pinned = true;
        assert!(
            CheckpointGroup::new(vec![pinned])
                .unwrap()
                .app_candidate()
                .is_none()
        );

        let mut active = stage(0, 0);
        active.stage_count = 1;
        active.parked = false;
        assert!(
            CheckpointGroup::new(vec![active])
                .unwrap()
                .app_candidate()
                .is_none()
        );
    }

    #[test]
    fn pending_copy_blocks_reclamation_advice() {
        let mut pending = stage(0, 0);
        pending.stage_count = 1;
        pending.layers[0].pending_copy = true;
        assert!(
            CheckpointGroup::new(vec![pending])
                .unwrap()
                .app_candidate()
                .is_none()
        );
    }

    #[test]
    fn pending_saved_image_copy_blocks_reclamation_advice() {
        let mut pending = stage(0, 0);
        pending.stage_count = 1;
        pending.pending_image_copy = true;
        assert!(
            CheckpointGroup::new(vec![pending])
                .unwrap()
                .app_candidate()
                .is_none()
        );
    }

    #[test]
    fn pending_live_checkpoint_copy_blocks_reclamation_advice() {
        let mut pending = stage(0, 0);
        pending.stage_count = 1;
        pending.pending_live_checkpoint_copy = true;
        assert!(
            CheckpointGroup::new(vec![pending])
                .unwrap()
                .app_candidate()
                .is_none()
        );
    }

    #[test]
    fn pending_copy_state_is_stage_local_but_blocks_the_whole_group() {
        let mut first = stage(0, 0);
        first.pending_image_copy = true;
        let second = stage(1, 8);
        let group = CheckpointGroup::new(vec![first, second]).unwrap();
        assert!(group.app_candidate().is_none());
    }

    #[test]
    fn partial_stage_group_is_rejected() {
        assert_eq!(
            CheckpointGroup::new(vec![stage(0, 0)]),
            Err(AdapterError::IncompleteStageGroup)
        );
    }

    #[test]
    fn duplicate_stage_and_cross_stage_layer_are_rejected() {
        assert_eq!(
            CheckpointGroup::new(vec![stage(0, 0), stage(0, 8)]),
            Err(AdapterError::DuplicateStage(0))
        );
        assert_eq!(
            CheckpointGroup::new(vec![stage(0, 0), stage(1, 0)]),
            Err(AdapterError::DuplicateLayer(0))
        );
    }

    #[test]
    fn inconsistent_prefix_extents_and_runtime_generations_are_rejected() {
        let mut invalid = stage(0, 0);
        invalid.unchanged_tokens = 2048;
        assert_eq!(invalid.validate(), Err(AdapterError::InvalidPrefixExtent));

        let mut second = stage(1, 8);
        second.runtime_generation += 1;
        assert_eq!(
            CheckpointGroup::new(vec![stage(0, 0), second]),
            Err(AdapterError::InconsistentStageGroup)
        );
    }

    #[test]
    fn aggregate_layer_count_is_bounded_across_all_stages() {
        let mut first = stage(0, 0);
        first.layers = (0..2049).map(layer).collect();
        let mut second = stage(1, 2049);
        second.layers = (2049..4097).map(layer).collect();

        assert_eq!(
            CheckpointGroup::new(vec![first, second]),
            Err(AdapterError::TooManyLayers)
        );
    }

    #[test]
    fn invalid_layer_geometry_is_rejected() {
        let mut invalid = stage(0, 0);
        invalid.stage_count = 1;
        invalid.layers[0].page_size = 0;
        assert_eq!(
            invalid.validate(),
            Err(AdapterError::InvalidLayerGeometry(0))
        );
    }
}
