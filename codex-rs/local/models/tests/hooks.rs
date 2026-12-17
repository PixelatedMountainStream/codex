//! Tests for the codex-local hooks in `codex-model-provider` (H2, H9). They live here, not in
//! the upstream crate, to keep the fork surface small; the global hook state needs its own process.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use codex_model_provider::{
    codec_inbound, codec_outbound, local_models_manager, register_local_models_factory,
};
use codex_model_provider_info::ModelProviderInfo;
use codex_models_manager::ModelOrigin;
use codex_models_manager::manager::{SharedModelsManager, StaticModelsManager};
use codex_protocol::models::ResponseItem;
use codex_protocol::openai_models::ModelsResponse;

static CALLS: AtomicUsize = AtomicUsize::new(0);

fn factory(_: &ModelProviderInfo) -> SharedModelsManager {
    CALLS.fetch_add(1, Ordering::SeqCst);
    Arc::new(StaticModelsManager::new(
        None,
        ModelsResponse::default(),
        ModelOrigin::Bundled,
    ))
}

fn named(name: &str) -> ModelProviderInfo {
    ModelProviderInfo {
        name: name.to_string(),
        ..Default::default()
    }
}

#[test]
fn local_models_factory_is_consulted_only_for_codex_local() {
    assert!(local_models_manager(&named("codex-local")).is_none());
    register_local_models_factory(factory);
    assert!(local_models_manager(&named("openai")).is_none());
    assert_eq!(CALLS.load(Ordering::SeqCst), 0);
    assert!(local_models_manager(&named("codex-local")).is_some());
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn local_codec_is_identity_when_unregistered() {
    let mut input = vec![ResponseItem::Other];
    let mut tools = None;
    codec_outbound(&mut tools, &mut input).unwrap();
    assert!(tools.is_none() && input == vec![ResponseItem::Other]);
    assert_eq!(codec_inbound(ResponseItem::Other), ResponseItem::Other);
}
