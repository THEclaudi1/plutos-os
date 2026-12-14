//! A model for each kind of work, chosen in agentd's `[models]`.

use std::sync::Arc;

use pikko_agent::ipc::{Job, Request, Response};
use pikko_agent::lock::NeverLocked;
use pikko_agent::model::{
    ChatClient, JobModelError, ModelChooser, Msg, OPENROUTER_KEY, OpenAiCompatClient, SpendTracker,
};
use pikko_agent::secrets::{MemoryStore, SecretStore};
use pikko_agent::service::Service;
use pikko_agent::undo::FallbackUndo;
use pikko_agent::{Executor, Policy, Registry};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn chooser(cloud: &MockServer, config: &std::path::Path, key: bool, cap: f64) -> ModelChooser {
    let store = MemoryStore::default();
    if key {
        store.set(OPENROUTER_KEY, "sk-test-fixture").unwrap();
    }
    ModelChooser::new(
        Arc::new(OpenAiCompatClient::local(
            "http://127.0.0.1:1/v1".into(),
            "local",
        )),
        format!("{}/v1", cloud.uri()),
        "default/cloud-model".into(),
        Arc::new(store),
        Arc::new(SpendTracker::new(cap)),
    )
    .with_config_file(config.to_path_buf())
}

async fn cloud() -> MockServer {
    let s = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"choices":[{"message":{"role":"assistant","content":"ok"}}],"usage":{"cost":0.0001}}),
        ))
        .mount(&s)
        .await;
    s
}

async fn model_sent(s: &MockServer) -> String {
    let reqs = s.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&reqs.last().unwrap().body).unwrap();
    body["model"].as_str().unwrap().to_string()
}

fn service(chooser: ModelChooser, tmp: &std::path::Path) -> Service {
    Service::new(
        Executor::new(
            Policy::defaults(),
            Registry::new(),
            Box::new(FallbackUndo::new(tmp.join("s"))),
        ),
        chooser,
        Arc::new(NeverLocked),
    )
}

#[tokio::test]
async fn set_job_model_rejects_odd_names() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("pikko/config.toml");
    let s = cloud().await;
    let c = chooser(&s, &config, true, 5.0);
    let long = "a".repeat(81);
    for bad in [
        "",
        "has space",
        "semi;colon",
        "new\nline",
        "quote\"d",
        "tab\t",
        "ünï",
        "a=b",
        long.as_str(),
        "$(x)",
        "x\\y",
    ] {
        assert_eq!(
            c.set_job_model(Job::Document, bad),
            Err(JobModelError::BadName),
            "{bad:?}"
        );
    }
    assert!(!config.exists(), "nothing was written");
    // Good names, including the longest allowed.
    for good in ["vendor/model-1:free", "gpt-4.1", "a", &"a".repeat(80)] {
        c.set_job_model(Job::Sheet, good).unwrap();
    }
    // Chat has no model of its own.
    assert_eq!(
        c.set_job_model(Job::Chat, "a/b"),
        Err(JobModelError::ChatJob)
    );

    // Through the service: refused in plain words, nothing saved.
    let svc = service(
        chooser(&s, &tmp.path().join("other.toml"), true, 5.0),
        tmp.path(),
    );
    let resp = svc
        .handle(Request::SetJobModel {
            job: Job::App,
            model: "bad name".into(),
        })
        .await;
    assert!(matches!(resp, Response::Refused { .. }), "{resp:?}");
    assert!(!tmp.path().join("other.toml").exists());
    let resp = svc
        .handle(Request::SetJobModel {
            job: Job::App,
            model: "good/name".into(),
        })
        .await;
    assert!(matches!(resp, Response::Done { .. }), "{resp:?}");
}

#[tokio::test]
async fn for_job_uses_the_configured_model() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config.toml");
    // Other settings in the file are kept when a model is set.
    std::fs::write(
        &config,
        "keep = \"me\"\n\n[models]\nslides = \"old/slides\"\n",
    )
    .unwrap();
    let s = cloud().await;
    let c = chooser(&s, &config, true, 5.0);
    c.set_job_model(Job::Document, "vendor/doc-model").unwrap();
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(
        text.contains("keep = \"me\"") && text.contains("slides = \"old/slides\""),
        "{text}"
    );

    let client = c.for_job(Job::Document);
    assert_eq!(client.model(), "vendor/doc-model");
    client.chat(&[Msg::user("hi")], &[]).await.unwrap();
    assert_eq!(model_sent(&s).await, "vendor/doc-model");
    assert_eq!(c.for_job(Job::Slides).model(), "old/slides");
}

#[tokio::test]
async fn for_job_falls_back_to_default() {
    let tmp = tempfile::tempdir().unwrap();
    let s = cloud().await;
    // No config file at all.
    let c = chooser(&s, &tmp.path().join("missing.toml"), true, 5.0);
    for job in [
        Job::Chat,
        Job::Document,
        Job::Sheet,
        Job::Slides,
        Job::App,
        Job::Rewrite,
    ] {
        assert_eq!(c.for_job(job).model(), "default/cloud-model", "{job:?}");
    }
    c.for_job(Job::Rewrite)
        .chat(&[Msg::user("hi")], &[])
        .await
        .unwrap();
    assert_eq!(model_sent(&s).await, "default/cloud-model");
    // A damaged value is ignored, and a job with no entry uses the default.
    let config = tmp.path().join("config.toml");
    std::fs::write(&config, "[models]\ndocument = \"bad name!\"\nsheet = 5\n").unwrap();
    let c = chooser(&s, &config, true, 5.0);
    assert_eq!(c.for_job(Job::Document).model(), "default/cloud-model");
    assert_eq!(c.for_job(Job::Sheet).model(), "default/cloud-model");
    assert_eq!(c.for_job(Job::App).model(), "default/cloud-model");
}

#[tokio::test]
async fn will_use_cloud_needs_a_key_no_device_only_and_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let s = cloud().await;
    let config = tmp.path().join("c.toml");
    assert!(chooser(&s, &config, true, 5.0).will_use_cloud().await);
    assert!(
        !chooser(&s, &config, false, 5.0).will_use_cloud().await,
        "no key"
    );
    assert!(
        !chooser(&s, &config, true, 0.0).will_use_cloud().await,
        "cap reached"
    );
    let c = chooser(&s, &config, true, 5.0);
    c.set_device_only(true);
    assert!(!c.will_use_cloud().await, "device only");
}
