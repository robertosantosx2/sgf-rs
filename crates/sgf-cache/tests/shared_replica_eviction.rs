use sgf_cache::{
    CompatibilityManifest, Digest, EventEnvelope, LogicalBlockId, NamespaceDigest, Parallelism,
    ReplicaLocation, RuntimeEvent, RuntimeEventProcessor,
};

const GENERATION: u64 = 9;

fn manifest() -> CompatibilityManifest {
    CompatibilityManifest {
        engine: "integration-test-engine".into(),
        runtime_abi: "event-v1".into(),
        runtime_build: "test-build".into(),
        model_fingerprint: "model".into(),
        model_config_fingerprint: "config".into(),
        tokenizer_fingerprint: "tokenizer".into(),
        template_fingerprint: "template".into(),
        execution_fingerprint: "default".into(),
        layer_layout_fingerprint: "layers".into(),
        kv_dtype: "bf16".into(),
        kv_layout: "paged".into(),
        kv_strides: vec![1],
        block_tokens: 16,
        head_geometry_fingerprint: "gqa".into(),
        rope_fingerprint: "rope".into(),
        attention_semantics_fingerprint: "causal".into(),
        multimodal_fingerprint: "none".into(),
        backend_fingerprint: "cpu".into(),
        tenant_scope: "tenant-a".into(),
        arena_generation: GENERATION,
        parallelism: Parallelism {
            tensor: 1,
            pipeline: 1,
            data: 1,
            tensor_rank: 0,
            pipeline_rank: 0,
            data_rank: 0,
        },
    }
}

fn block() -> LogicalBlockId {
    LogicalBlockId {
        namespace: NamespaceDigest(Digest([1; 32])),
        prefix_digest: Digest([2; 32]),
    }
}

fn host() -> ReplicaLocation {
    ReplicaLocation::Host {
        object: 7,
        generation: GENERATION,
    }
}

fn hbm() -> ReplicaLocation {
    ReplicaLocation::InstanceHbm {
        instance: 0,
        allocation: 8,
        generation: GENERATION,
    }
}

fn processor() -> RuntimeEventProcessor {
    let mut processor = RuntimeEventProcessor::new();
    processor
        .apply(&EventEnvelope::new(
            1,
            GENERATION,
            RuntimeEvent::RuntimeStarted {
                manifest: manifest(),
            },
        ))
        .unwrap();
    processor
}

fn apply(processor: &mut RuntimeEventProcessor, sequence: u64, event: RuntimeEvent) {
    processor
        .apply(&EventEnvelope::new(sequence, GENERATION, event))
        .unwrap();
}
#[test]
fn evicting_one_replica_preserves_the_logical_block_and_other_copy() {
    let id = block();
    let source = host();
    let destination = hbm();
    let mut processor = processor();

    apply(
        &mut processor,
        2,
        RuntimeEvent::ReplicaPublished {
            block: id,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        3,
        RuntimeEvent::ReplicaPublished {
            block: id,
            location: destination.clone(),
        },
    );
    apply(
        &mut processor,
        4,
        RuntimeEvent::EvictionProposed {
            block: id,
            location: destination.clone(),
        },
    );
    apply(
        &mut processor,
        5,
        RuntimeEvent::EvictionCommitted {
            block: id,
            location: destination.clone(),
        },
    );

    let metrics = processor.metrics();
    assert!(processor.contains_replica(&id, &source));
    assert!(!processor.contains_replica(&id, &destination));
    assert_eq!(metrics.logical_blocks, 1);
    assert_eq!(metrics.evictions_committed, 1);
}
