use sgf_cache::{
    CompatibilityManifest, Digest, EventEnvelope, EventReplayError, LogicalBlockId,
    NamespaceDigest, Parallelism, ReplicaLocation, RuntimeEvent, RuntimeEventProcessor,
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
fn rejected_transfer_commit_is_atomic_and_can_retry_after_source_is_repinned() {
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
        RuntimeEvent::PinAcquired {
            block: id,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        4,
        RuntimeEvent::TransferStarted {
            transfer_id: 1,
            block: id,
            source: source.clone(),
            destination: destination.clone(),
            generation: GENERATION,
        },
    );
    apply(
        &mut processor,
        5,
        RuntimeEvent::PinReleased {
            block: id,
            location: source.clone(),
        },
    );

    let before_rejected_commit = processor.metrics();
    assert_eq!(
        processor.apply(&EventEnvelope::new(
            6,
            GENERATION,
            RuntimeEvent::TransferCommitted {
                transfer_id: 1,
                observed_generation: GENERATION,
            },
        )),
        Err(EventReplayError::TransferRejected)
    );
    assert_eq!(processor.metrics(), before_rejected_commit);
    assert!(processor.contains_replica(&id, &source));
    assert!(!processor.contains_replica(&id, &destination));
    assert_eq!(processor.metrics().active_transfers, 1);

    apply(
        &mut processor,
        6,
        RuntimeEvent::PinAcquired {
            block: id,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        7,
        RuntimeEvent::TransferCommitted {
            transfer_id: 1,
            observed_generation: GENERATION,
        },
    );

    assert!(processor.contains_replica(&id, &source));
    assert!(processor.contains_replica(&id, &destination));
    assert_eq!(processor.metrics().transfers_committed, 1);
    assert_eq!(processor.metrics().active_transfers, 0);
    assert_eq!(processor.metrics().active_pins, 1);
}
