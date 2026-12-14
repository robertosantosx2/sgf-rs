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
fn pinned_replica_eviction_proposal_is_rejected_without_state_mutation() {
    let id = block();
    let location = host();
    let mut processor = processor();

    apply(
        &mut processor,
        2,
        RuntimeEvent::ReplicaPublished {
            block: id,
            location: location.clone(),
        },
    );
    apply(
        &mut processor,
        3,
        RuntimeEvent::PinAcquired {
            block: id,
            location: location.clone(),
        },
    );
    let before = processor.metrics();

    let result = processor.apply(&EventEnvelope::new(
        4,
        GENERATION,
        RuntimeEvent::EvictionProposed {
            block: id,
            location: location.clone(),
        },
    ));

    assert_eq!(result, Err(sgf_cache::EventReplayError::PinnedReplica));
    assert_eq!(processor.metrics(), before);
    assert!(processor.contains_replica(&id, &location));
    assert_eq!(processor.metrics().active_pins, 1);
}
