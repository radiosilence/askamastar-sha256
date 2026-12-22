//! Chrome with one window, used as a person uses it: its mouse and keyboard, not a script's `click()`, which Chrome
//! tells apart where it matters here. It is driven over the `DevTools` protocol.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::time::{Instant, sleep};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

/// How long anything is given to happen.
const PATIENCE: Duration = Duration::from_secs(10);

pub struct Chrome {
    process: Child,
    profile: PathBuf,
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    session: Option<String>,
    asked: u64,
    /// What scripts threw.
    thrown: Vec<String>,
}

/// `CHROME`, or where one is usually installed.
fn program() -> PathBuf {
    let usual = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
    ];
    let named = std::env::var_os("CHROME").map(PathBuf::from);
    named
        .or_else(|| usual.map(PathBuf::from).into_iter().find(|p| p.exists()))
        .expect("Chrome is installed, or CHROME says where it is")
}

async fn socket_of(profile: &Path) -> String {
    let since = Instant::now();
    loop {
        if let Ok(said) = std::fs::read_to_string(profile.join("DevToolsActivePort"))
            && let Some((port, path)) = said.split_once('\n')
            && !path.is_empty()
        {
            return format!("ws://127.0.0.1:{port}{path}");
        }
        assert!(since.elapsed() < PATIENCE, "Chrome did not start");
        sleep(Duration::from_millis(20)).await;
    }
}

impl Chrome {
    pub async fn open(url: &str) -> Self {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let nth = STARTED.fetch_add(1, Ordering::Relaxed);
        let profile = std::env::temp_dir().join(format!("askamastar-{}-{nth}", std::process::id()));
        let process = Command::new(program())
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--disable-extensions",
                "--disable-background-networking",
                "--window-size=1000,800",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (socket, _) = connect_async(socket_of(&profile).await).await.unwrap();
        let mut chrome = Self {
            process,
            profile,
            socket,
            session: None,
            asked: 0,
            thrown: Vec::new(),
        };
        let target = json!({"url": "about:blank"});
        let target = chrome.ask("Target.createTarget", target).await;
        let attach = json!({"targetId": target["targetId"], "flatten": true});
        let session = chrome.ask("Target.attachToTarget", attach).await;
        chrome.session = session["sessionId"].as_str().map(str::to_owned);
        chrome.ask("Runtime.enable", json!({})).await;
        chrome.ask("Page.enable", json!({})).await;
        chrome.ask("Page.navigate", json!({"url": url})).await;
        chrome
            .until("location.href != 'about:blank' && document.readyState == 'complete' && !!document.body.visit")
            .await;
        chrome
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let mut said = json!({"id": self.asked, "method": method, "params": params});
        if let Some(session) = &self.session {
            said["sessionId"] = json!(session);
        }
        let said = Message::text(said.to_string());
        self.socket.send(said).await.unwrap();
        loop {
            let heard = self.socket.next().await.expect("Chrome is open").unwrap();
            let Ok(heard) = serde_json::from_str::<Value>(heard.to_text().unwrap_or_default())
            else {
                continue;
            };
            if heard["method"] == "Runtime.exceptionThrown" {
                self.thrown.push(heard["params"].to_string());
            }
            if heard["id"] == self.asked {
                return heard["result"].clone();
            }
        }
    }

    /// What `expression` is on the page, or null where it has no value or the page is on its way to another.
    pub async fn read(&mut self, expression: &str) -> Value {
        let params = json!({"expression": expression, "returnByValue": true});
        self.ask("Runtime.evaluate", params).await["result"]["value"].clone()
    }

    /// Waits for `expression` to be true.
    pub async fn until(&mut self, expression: &str) {
        let since = Instant::now();
        while self.read(expression).await != json!(true) {
            if since.elapsed() > PATIENCE {
                let page = self.read("location.href + '\\n' + document.body.outerHTML.slice(0, 200) + '\\n' + document.body.innerText.slice(0, 900)").await;
                let page = page.as_str().unwrap_or_default();
                panic!("never came to be: {expression}\n{page}\n{:?}", self.thrown);
            }
            sleep(Duration::from_millis(20)).await;
        }
    }

    /// Checks that `expression` comes to be true, and is still for longer than anything on its way takes to arrive.
    pub async fn settles(&mut self, expression: &str) {
        self.until(expression).await;
        for _ in 0..20 {
            sleep(Duration::from_millis(50)).await;
            let holds = self.read(expression).await;
            assert_eq!(holds, json!(true), "no longer: {expression}");
        }
    }

    /// Presses the middle of what `selector` finds.
    pub async fn press(&mut self, selector: &str) {
        let place = format!(
            "(at => [at.x + at.width / 2, at.y + at.height / 2])((el => (el.scrollIntoViewIfNeeded(), \
             el.getBoundingClientRect()))(document.querySelector({})))",
            json!(selector)
        );
        let at = self.read(&place).await;
        assert!(at.is_array(), "there is no {selector}");
        for (kind, button) in [
            ("mouseMoved", "none"),
            ("mousePressed", "left"),
            ("mouseReleased", "left"),
        ] {
            let event =
                json!({"type": kind, "x": at[0], "y": at[1], "button": button, "clickCount": 1});
            self.ask("Input.dispatchMouseEvent", event).await;
        }
    }

    /// Types `text` where `selector` is, a letter at a time.
    pub async fn write(&mut self, selector: &str, text: &str) {
        self.press(selector).await;
        for letter in text.chars() {
            self.ask("Input.insertText", json!({"text": letter.to_string()}))
                .await;
        }
    }

    /// Goes `by` entries through the history, without waiting for the page to be shown.
    pub async fn go(&mut self, by: i64) {
        let history = self.ask("Page.getNavigationHistory", json!({})).await;
        let to = history["currentIndex"].as_i64().unwrap() + by;
        let entry = &history["entries"][usize::try_from(to).unwrap()]["id"];
        self.ask("Page.navigateToHistoryEntry", json!({"entryId": entry}))
            .await;
        while self.ask("Page.getNavigationHistory", json!({})).await["currentIndex"] != to {
            sleep(Duration::from_millis(5)).await;
        }
    }

    /// Checks that no script failed, and closes it.
    pub async fn close(mut self) {
        self.read("1").await;
        assert!(self.thrown.is_empty(), "{:#?}", self.thrown);
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.process.start_kill();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}
