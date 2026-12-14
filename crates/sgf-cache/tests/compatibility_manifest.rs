use sgf_cache::{CompatibilityManifest, ManifestError, Parallelism};

type ManifestMutation = Box<dyn Fn(&mut CompatibilityManifest)>;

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
            tensor: 2,
            pipeline: 2,
            data: 2,
            tensor_rank: 1,
            pipeline_rank: 0,
            data_rank: 0,
        },
    }
}

#[test]
fn canonical_manifest_encoding_is_deterministic() {
    let value = manifest();
    assert_eq!(
        value.canonical_bytes().unwrap(),
        value.canonical_bytes().unwrap()
    );
}

#[test]
fn every_compatibility_dimension_changes_the_canonical_identity() {
    let original = manifest();
    let baseline = original.canonical_bytes().unwrap();
    let mutations: Vec<ManifestMutation> = vec![
        Box::new(|m| m.engine.push_str("-other")),
        Box::new(|m| m.runtime_abi.push_str("-other")),
        Box::new(|m| m.runtime_build.push_str("-other")),
        Box::new(|m| m.model_fingerprint.push_str("-other")),
        Box::new(|m| m.model_config_fingerprint.push_str("-other")),
        Box::new(|m| m.tokenizer_fingerprint.push_str("-other")),
        Box::new(|m| m.template_fingerprint.push_str("-other")),
        Box::new(|m| m.execution_fingerprint.push_str("-other")),
        Box::new(|m| m.layer_layout_fingerprint.push_str("-other")),
        Box::new(|m| m.kv_dtype.push_str("-other")),
        Box::new(|m| m.kv_layout.push_str("-other")),
        Box::new(|m| m.kv_strides[0] += 1),
        Box::new(|m| m.block_tokens += 1),
        Box::new(|m| m.head_geometry_fingerprint.push_str("-other")),
        Box::new(|m| m.rope_fingerprint.push_str("-other")),
        Box::new(|m| m.attention_semantics_fingerprint.push_str("-other")),
        Box::new(|m| m.multimodal_fingerprint.push_str("-other")),
        Box::new(|m| m.backend_fingerprint.push_str("-other")),
        Box::new(|m| m.tenant_scope.push_str("-other")),
        Box::new(|m| m.arena_generation += 1),
        Box::new(|m| m.parallelism.tensor += 1),
        Box::new(|m| m.parallelism.pipeline += 1),
        Box::new(|m| m.parallelism.data += 1),
        Box::new(|m| m.parallelism.tensor_rank = 0),
        Box::new(|m| m.parallelism.pipeline_rank = 1),
        Box::new(|m| m.parallelism.data_rank = 1),
    ];

    for (index, mutate) in mutations.iter().enumerate() {
        let mut changed = original.clone();
        mutate(&mut changed);
        assert_ne!(
            changed.canonical_bytes().unwrap(),
            baseline,
            "compatibility dimension {index} did not affect canonical bytes"
        );
    }
}

#[test]
fn incomplete_layout_and_invalid_parallelism_are_rejected() {
    let mut value = manifest();
    value.kv_strides.clear();
    assert_eq!(value.canonical_bytes(), Err(ManifestError::EmptyStrides));

    let mut value = manifest();
    value.parallelism.pipeline = 0;
    assert_eq!(value.canonical_bytes(), Err(ManifestError::ZeroDimension));

    let mut value = manifest();
    value.parallelism.data_rank = value.parallelism.data;
    assert_eq!(value.canonical_bytes(), Err(ManifestError::RankOutOfRange));
}

#[test]
fn all_required_text_fields_fail_closed_when_empty() {
    let mutations: Vec<Box<dyn Fn(&mut CompatibilityManifest)>> = vec![
        Box::new(|m| m.engine.clear()),
        Box::new(|m| m.runtime_abi.clear()),
        Box::new(|m| m.runtime_build.clear()),
        Box::new(|m| m.model_fingerprint.clear()),
        Box::new(|m| m.model_config_fingerprint.clear()),
        Box::new(|m| m.tokenizer_fingerprint.clear()),
        Box::new(|m| m.template_fingerprint.clear()),
        Box::new(|m| m.execution_fingerprint.clear()),
        Box::new(|m| m.layer_layout_fingerprint.clear()),
        Box::new(|m| m.kv_dtype.clear()),
        Box::new(|m| m.kv_layout.clear()),
        Box::new(|m| m.head_geometry_fingerprint.clear()),
        Box::new(|m| m.rope_fingerprint.clear()),
        Box::new(|m| m.attention_semantics_fingerprint.clear()),
        Box::new(|m| m.multimodal_fingerprint.clear()),
        Box::new(|m| m.backend_fingerprint.clear()),
        Box::new(|m| m.tenant_scope.clear()),
    ];

    for (index, mutate) in mutations.iter().enumerate() {
        let mut changed = manifest();
        mutate(&mut changed);
        assert!(
            matches!(changed.canonical_bytes(), Err(ManifestError::EmptyField(_))),
            "required text field {index} was accepted while empty"
        );
    }
}
