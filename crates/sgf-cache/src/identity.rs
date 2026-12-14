//! Versioned canonical compatibility identity for exact-KV reuse.
//! Serializes runtime compatibility facts deterministically and delegates cryptographic
//! hashing to the integration layer. No non-cryptographic production hash is provided.

use std::fmt;

/// Canonical serialization format version.
pub const MANIFEST_FORMAT_VERSION: u16 = 1;

/// Tensor-, pipeline- and data-parallel topology.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Parallelism {
    /// Tensor-parallel world size.
    pub tensor: u32,
    /// Pipeline-parallel world size.
    pub pipeline: u32,
    /// Data-parallel world size.
    pub data: u32,
    /// Rank within the tensor-parallel dimension.
    pub tensor_rank: u32,
    /// Rank within the pipeline-parallel dimension.
    pub pipeline_rank: u32,
    /// Rank within the data-parallel dimension.
    pub data_rank: u32,
}

/// Required compatibility facts for exact KV reuse.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatibilityManifest {
    /// Engine/runtime family.
    pub engine: String,
    /// Runtime cache ABI version.
    pub runtime_abi: String,
    /// Immutable runtime build identifier.
    pub runtime_build: String,
    /// Immutable model weights/checkpoint fingerprint.
    pub model_fingerprint: String,
    /// Model architecture/configuration fingerprint.
    pub model_config_fingerprint: String,
    /// Tokenizer vocabulary and merge fingerprint.
    pub tokenizer_fingerprint: String,
    /// Chat template and system-prompt identity.
    pub template_fingerprint: String,
    /// Adapter/LoRA and execution-mode identity.
    pub execution_fingerprint: String,
    /// Attention, layer map and hybrid recurrent-state layout identity.
    pub layer_layout_fingerprint: String,
    /// KV dtype and quantization identity.
    pub kv_dtype: String,
    /// Physical KV layout identifier.
    pub kv_layout: String,
    /// Physical KV tensor strides in element units.
    pub kv_strides: Vec<u64>,
    /// Number of tokens represented by one cache block.
    pub block_tokens: u32,
    /// Query/KV head geometry and GQA/MQA grouping identity.
    pub head_geometry_fingerprint: String,
    /// RoPE variant, scaling and position semantics.
    pub rope_fingerprint: String,
    /// Causal mask and sliding-window semantics.
    pub attention_semantics_fingerprint: String,
    /// Multimodal payload identity and frame/patch ordering rules.
    pub multimodal_fingerprint: String,
    /// Device/backend and runtime-specific tensor ABI.
    pub backend_fingerprint: String,
    /// Tenant/security-domain namespace.
    pub tenant_scope: String,
    /// Process/arena generation for process-scoped allocations.
    pub arena_generation: u64,
    /// Parallel execution topology.
    pub parallelism: Parallelism,
}

/// Errors returned while validating or serializing a compatibility manifest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManifestError {
    /// A required textual compatibility field is empty.
    EmptyField(&'static str),
    /// Physical KV strides were not supplied.
    EmptyStrides,
    /// A field length cannot be represented by the canonical length prefix.
    FieldTooLong,
    /// Block size or one parallelism world-size dimension is zero.
    ZeroDimension,
    /// A physical KV tensor stride is zero.
    ZeroStride,
    /// The process/arena generation is zero.
    ZeroArenaGeneration,
    /// A parallelism rank is outside its corresponding world-size dimension.
    RankOutOfRange,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => {
                write!(formatter, "required manifest field is empty: {field}")
            }
            Self::EmptyStrides => formatter.write_str("KV strides must not be empty"),
            Self::FieldTooLong => {
                formatter.write_str("manifest field exceeds canonical length limit")
            }
            Self::ZeroDimension => {
                formatter.write_str("block size and parallelism dimensions must be non-zero")
            }
            Self::ZeroStride => formatter.write_str("KV tensor strides must be non-zero"),
            Self::ZeroArenaGeneration => {
                formatter.write_str("arena generation must be non-zero")
            }
            Self::RankOutOfRange => {
                formatter.write_str("parallelism rank is outside its world-size dimension")
            }
        }
    }
}

impl std::error::Error for ManifestError {}

/// Cryptographic digest implementation supplied by the runtime/integration layer.
///
/// Production callers must use a collision-resistant digest and keep its algorithm/version
/// stable for the lifetime of persisted cache metadata.
pub trait DigestProvider {
    /// Hashes the exact byte sequence and returns a 256-bit digest.
    fn digest(&self, bytes: &[u8]) -> super::Digest;
}

impl CompatibilityManifest {
    /// Validates required fields and returns deterministic, versioned canonical bytes.
    ///
    /// The encoding uses a domain separator, fixed field order, explicit field tags,
    /// little-endian integers and length-prefixed UTF-8 strings.
    ///
    /// # Errors
    ///
    /// Returns ManifestError when a required field is empty, the stride list is empty,
    /// or a string length cannot be represented by the encoding.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ManifestError> {
        let mut output = b"SGF-KV-COMPAT\0".to_vec();
        output.extend_from_slice(&MANIFEST_FORMAT_VERSION.to_le_bytes());
        let fields = [
            ("engine", self.engine.as_str()),
            ("runtime_abi", self.runtime_abi.as_str()),
            ("runtime_build", self.runtime_build.as_str()),
            ("model_fingerprint", self.model_fingerprint.as_str()),
            (
                "model_config_fingerprint",
                self.model_config_fingerprint.as_str(),
            ),
            ("tokenizer_fingerprint", self.tokenizer_fingerprint.as_str()),
            ("template_fingerprint", self.template_fingerprint.as_str()),
            ("execution_fingerprint", self.execution_fingerprint.as_str()),
            (
                "layer_layout_fingerprint",
                self.layer_layout_fingerprint.as_str(),
            ),
            ("kv_dtype", self.kv_dtype.as_str()),
            ("kv_layout", self.kv_layout.as_str()),
            (
                "head_geometry_fingerprint",
                self.head_geometry_fingerprint.as_str(),
            ),
            ("rope_fingerprint", self.rope_fingerprint.as_str()),
            (
                "attention_semantics_fingerprint",
                self.attention_semantics_fingerprint.as_str(),
            ),
            (
                "multimodal_fingerprint",
                self.multimodal_fingerprint.as_str(),
            ),
            ("backend_fingerprint", self.backend_fingerprint.as_str()),
            ("tenant_scope", self.tenant_scope.as_str()),
        ];
        for (tag, value) in fields {
            if value.is_empty() {
                return Err(ManifestError::EmptyField(tag));
            }
            write_field(&mut output, tag, value)?;
        }
        if self.kv_strides.is_empty() {
            return Err(ManifestError::EmptyStrides);
        }
        if self.kv_strides.contains(&0) {
            return Err(ManifestError::ZeroStride);
        }
        if self.arena_generation == 0 {
            return Err(ManifestError::ZeroArenaGeneration);
        }
        if self.block_tokens == 0
            || self.parallelism.tensor == 0
            || self.parallelism.pipeline == 0
            || self.parallelism.data == 0
        {
            return Err(ManifestError::ZeroDimension);
        }
        if self.parallelism.tensor_rank >= self.parallelism.tensor
            || self.parallelism.pipeline_rank >= self.parallelism.pipeline
            || self.parallelism.data_rank >= self.parallelism.data
        {
            return Err(ManifestError::RankOutOfRange);
        }
        output.extend_from_slice(&self.block_tokens.to_le_bytes());
        output.extend_from_slice(&self.arena_generation.to_le_bytes());
        output.extend_from_slice(&self.parallelism.tensor.to_le_bytes());
        output.extend_from_slice(&self.parallelism.pipeline.to_le_bytes());
        output.extend_from_slice(&self.parallelism.data.to_le_bytes());
        output.extend_from_slice(&self.parallelism.tensor_rank.to_le_bytes());
        output.extend_from_slice(&self.parallelism.pipeline_rank.to_le_bytes());
        output.extend_from_slice(&self.parallelism.data_rank.to_le_bytes());
        let stride_count =
            u64::try_from(self.kv_strides.len()).map_err(|_| ManifestError::FieldTooLong)?;
        output.extend_from_slice(&stride_count.to_le_bytes());
        for stride in &self.kv_strides {
            output.extend_from_slice(&stride.to_le_bytes());
        }
        Ok(output)
    }

    /// Computes the compatibility namespace with the supplied cryptographic provider.
    ///
    /// # Errors
    ///
    /// Returns ManifestError when the manifest is incomplete or invalid.
    pub fn namespace_digest(
        &self,
        provider: &impl DigestProvider,
    ) -> Result<super::NamespaceDigest, ManifestError> {
        self.canonical_bytes()
            .map(|bytes| super::NamespaceDigest(provider.digest(&bytes)))
    }
}

/// Computes a domain-separated chained prefix digest for one exact cache block.
///
/// canonical_block must encode token IDs and/or multimodal content identity, not display text.
/// A digest hit remains only a lookup candidate; the runtime must still verify representation
/// metadata and physical tensor validity before reuse.
#[must_use]
pub fn chained_prefix_digest(
    provider: &impl DigestProvider,
    namespace: super::NamespaceDigest,
    parent: Option<super::Digest>,
    canonical_block: &[u8],
) -> super::Digest {
    let mut bytes = b"SGF-KV-PREFIX\0".to_vec();
    bytes.extend_from_slice(&MANIFEST_FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&namespace.0.0);
    match parent {
        Some(digest) => {
            bytes.push(1);
            bytes.extend_from_slice(&digest.0);
        }
        None => bytes.push(0),
    }
    let length = u64::try_from(canonical_block.len()).unwrap_or(u64::MAX);
    bytes.extend_from_slice(&length.to_le_bytes());
    bytes.extend_from_slice(canonical_block);
    provider.digest(&bytes)
}

fn write_field(output: &mut Vec<u8>, tag: &str, value: &str) -> Result<(), ManifestError> {
    let tag_length = u16::try_from(tag.len()).map_err(|_| ManifestError::FieldTooLong)?;
    let value_length = u64::try_from(value.len()).map_err(|_| ManifestError::FieldTooLong)?;
    output.extend_from_slice(&tag_length.to_le_bytes());
    output.extend_from_slice(tag.as_bytes());
    output.extend_from_slice(&value_length.to_le_bytes());
    output.extend_from_slice(value.as_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Deterministic test-only mixer; deliberately not a cryptographic digest.
    struct TestDigest;

    impl DigestProvider for TestDigest {
        fn digest(&self, bytes: &[u8]) -> super::super::Digest {
            let mut output = [0_u8; 32];
            for (index, byte) in bytes.iter().enumerate() {
                let slot = index % output.len();
                output[slot] = output[slot].wrapping_mul(31).wrapping_add(*byte);
            }
            super::super::Digest(output)
        }
    }

    fn manifest() -> CompatibilityManifest {
        CompatibilityManifest {
            engine: "tensorfold".into(),
            runtime_abi: "kv-abi-v1".into(),
            runtime_build: "build-123".into(),
            model_fingerprint: "model-sha256".into(),
            model_config_fingerprint: "config-sha256".into(),
            tokenizer_fingerprint: "tokenizer-sha256".into(),
            template_fingerprint: "template-sha256".into(),
            execution_fingerprint: "adapter-none".into(),
            layer_layout_fingerprint: "gqa-32-8".into(),
            kv_dtype: "bf16".into(),
            kv_layout: "paged-kv-v1".into(),
            kv_strides: vec![4096, 128, 1],
            block_tokens: 16,
            head_geometry_fingerprint: "q32-kv8-d128".into(),
            rope_fingerprint: "rope-theta-1m".into(),
            attention_semantics_fingerprint: "causal-full".into(),
            multimodal_fingerprint: "image-frame-v1".into(),
            backend_fingerprint: "cpu-avx2".into(),
            tenant_scope: "tenant-a".into(),
            arena_generation: 7,
            parallelism: Parallelism {
                tensor: 1,
                pipeline: 1,
                data: 2,
                tensor_rank: 0,
                pipeline_rank: 0,
                data_rank: 0,
            },
        }
    }

    #[test]
    fn canonical_encoding_is_deterministic_and_sensitive_to_compatibility_fields() {
        let original = manifest();
        assert_eq!(
            original.canonical_bytes(),
            original.clone().canonical_bytes()
        );
        let mut changed = original.clone();
        changed.kv_dtype = "fp8".into();
        assert_ne!(original.canonical_bytes(), changed.canonical_bytes());
    }

    #[test]
    fn missing_required_field_is_rejected() {
        let mut value = manifest();
        value.tenant_scope.clear();
        assert_eq!(
            value.canonical_bytes(),
            Err(ManifestError::EmptyField("tenant_scope"))
        );
    }

    #[test]
    fn zero_dimensions_and_out_of_range_ranks_are_rejected() {
        let mut value = manifest();
        value.block_tokens = 0;
        assert_eq!(value.canonical_bytes(), Err(ManifestError::ZeroDimension));

        let mut value = manifest();
        value.parallelism.tensor_rank = value.parallelism.tensor;
        assert_eq!(value.canonical_bytes(), Err(ManifestError::RankOutOfRange));
    }


    #[test]
    fn zero_physical_strides_and_arena_generation_are_rejected() {
        let mut value = manifest();
        value.kv_strides[1] = 0;
        assert_eq!(value.canonical_bytes(), Err(ManifestError::ZeroStride));

        let mut value = manifest();
        value.arena_generation = 0;
        assert_eq!(
            value.canonical_bytes(),
            Err(ManifestError::ZeroArenaGeneration)
        );
    }

    #[test]
    fn namespace_digest_uses_injected_provider() {
        let digest = manifest().namespace_digest(&TestDigest).unwrap();
        assert_ne!(digest.0.0, [0; 32]);
    }

    #[test]
    fn chained_prefix_digest_depends_on_parent_and_namespace() {
        let provider = TestDigest;
        let namespace = manifest().namespace_digest(&provider).unwrap();
        let first = chained_prefix_digest(&provider, namespace, None, b"block-1");
        let next = chained_prefix_digest(&provider, namespace, Some(first), b"block-2");
        let other_parent = chained_prefix_digest(&provider, namespace, None, b"block-2");
        assert_ne!(next, other_parent);
    }

    #[test]
    fn tenant_scope_changes_namespace() {
        let provider = TestDigest;
        let first = manifest().namespace_digest(&provider).unwrap();
        let mut other = manifest();
        other.tenant_scope = "tenant-b".into();
        assert_ne!(first, other.namespace_digest(&provider).unwrap());
    }
}
