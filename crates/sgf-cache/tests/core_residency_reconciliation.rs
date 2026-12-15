use sgf_cache::{
    CompatibilityManifest, Digest, EventEnvelope, LogicalBlockId, NamespaceDigest, Parallelism,
    ReplicaLocation, RuntimeEvent, RuntimeEventProcessor,
};

fn manifest() -> CompatibilityManifest {
    CompatibilityManifest {
        engine: "test-engine".into(),
        runtime_abi: "event-v1".into(),
        runtime_build: "build-1".into(),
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
        arena_generation: 9,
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
        generation: 9,
    }
}

fn hbm() -> ReplicaLocation {
    ReplicaLocation::InstanceHbm {
        instance: 0,
        allocation: 8,
        generation: 9,
    }
}

fn apply(processor: &mut RuntimeEventProcessor, sequence: u64, event: RuntimeEvent) {
    processor
        .apply(&EventEnvelope::new(sequence, 9, event))
        .expect("valid lifecycle event");
}

#[test]
fn app_projection_inputs_follow_only_confirmed_core_lifecycle_state() {
    let mut processor = RuntimeEventProcessor::new();
    let block = block();
    let source = host();
    let destination = hbm();

    apply(
        &mut processor,
        1,
        RuntimeEvent::RuntimeStarted {
            manifest: manifest(),
        },
    );
    apply(
        &mut processor,
        2,
        RuntimeEvent::ReplicaPublished {
            block,
            location: source.clone(),
        },
    );
    assert_eq!(processor.replicas_for(&block), vec![source.clone()]);

    apply(
        &mut processor,
        3,
        RuntimeEvent::PinAcquired {
            block,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        4,
        RuntimeEvent::TransferStarted {
            transfer_id: 1,
            block,
            source: source.clone(),
            destination: destination.clone(),
            generation: 9,
        },
    );
    apply(
        &mut processor,
        5,
        RuntimeEvent::TransferAborted { transfer_id: 1 },
    );
    assert_eq!(
        processor.replicas_for(&block),
        vec![source.clone()],
        "an aborted transfer must never appear as an APP-visible replica"
    );

    apply(
        &mut processor,
        6,
        RuntimeEvent::PinReleased {
            block,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        7,
        RuntimeEvent::PinAcquired {
            block,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        8,
        RuntimeEvent::TransferStarted {
            transfer_id: 2,
            block,
            source: source.clone(),
            destination: destination.clone(),
            generation: 9,
        },
    );
    apply(
        &mut processor,
        9,
        RuntimeEvent::TransferCommitted {
            transfer_id: 2,
            observed_generation: 9,
        },
    );
    assert_eq!(
        processor.replicas_for(&block),
        vec![source.clone(), destination.clone()],
        "the destination becomes visible only after commit"
    );

    apply(
        &mut processor,
        10,
        RuntimeEvent::PinReleased {
            block,
            location: source.clone(),
        },
    );
    apply(
        &mut processor,
        11,
        RuntimeEvent::EvictionCommitted {
            block,
            location: source,
        },
    );
    assert_eq!(processor.replicas_for(&block), vec![destination.clone()]);

    apply(
        &mut processor,
        12,
        RuntimeEvent::EvictionCommitted {
            block,
            location: destination,
        },
    );
    assert!(processor.replicas_for(&block).is_empty());
}
