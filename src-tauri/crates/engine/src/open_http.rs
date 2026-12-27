//! HTTPS requests over connections kept open between them, from a runtime of their own, so one
//! asked soon after another skips connecting: the decision models' (decisions.rs) and Apple's push
//! service's (phonepush.rs), each with a client of its own. The headers and the body never leave the
//! process, unlike a call through curl (http.rs), which hands them to it.

use std::sync::mpsc::channel;
use std::time::Duration;

pub(crate) struct Http {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
}

impl Http {
    /// A client as `build` leaves it, on a runtime whose thread is called `thread`.
    pub(crate) fn start(thread: &str, build: impl FnOnce(reqwest::ClientBuilder) -> reqwest::ClientBuilder) -> Result<Http, String> {
        // reqwest's rustls comes without a crypto provider here, and iroh names its own wherever
        // it connects: iroh's (ring, with post-quantum key exchange) is the process's, unless
        // something installed another first.
        let _ = std::sync::Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name(thread)
            // What it carries is mostly what a person waits on: the quick panel's answer.
            .on_thread_start(crate::os::system::user_initiated_thread)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let client = reqwest::Client::builder()
            // As curl without `-L`: a redirect is the provider's answer, never followed, so the
            // key and the text go only to its endpoint.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!("codealong/{}", crate::APP_VERSION));
        let client = build(client).build().map_err(|e| e.to_string())?;
        Ok(Http { runtime, client })
    }

    /// POSTs a JSON body to `url`: the status and the reply, or why there's none.
    pub(crate) fn post(&self, url: &str, headers: Vec<(String, String)>, body: String, timeout: Duration) -> Result<(String, String), String> {
        let mut request = self.client.post(url).timeout(timeout).header("Content-Type", "application/json").header("Accept", "application/json").body(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let (tx, rx) = channel();
        // Waited for on a channel, not with `block_on`, so it can be asked from any thread, one of
        // another runtime's too.
        self.runtime.spawn(async move {
            let reply = async {
                let r = request.send().await?;
                let status = r.status().as_u16().to_string();
                Ok::<_, reqwest::Error>((status, r.text().await?))
            };
            let _ = tx.send(reply.await.map_err(|e| format!("{:#}", anyhow::Error::from(e))));
        });
        rx.recv().map_err(|_| "the request ended without a reply".to_string())?
    }
}
