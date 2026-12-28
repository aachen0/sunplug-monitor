//! 后台轮询线程：网络请求全部在后台执行，通过 channel 与 UI 线程通信

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use crate::api::{ApiErrorKind, ApiClient, DeviceData};
use crate::token;

pub enum Cmd {
    /// 拉取全部设备状态
    Fetch,
    /// 更新认证信息（保存设置 / 抓到新 Token 后）
    SetAuth {
        token: String,
        refresh_token: String,
        client_id: String,
    },
    /// 立即尝试刷新 Token
    RefreshToken,
}

pub enum Event {
    Fetched {
        devices: Vec<DeviceData>,
    },
    FetchFailed {
        message: String,
        auth_expired: bool,
    },
    TokenRefreshed {
        access_token: String,
        refresh_token: Option<String>,
    },
    TokenRefreshFailed {
        message: String,
    },
}

struct Auth {
    token: String,
    refresh_token: String,
    client_id: String,
}

impl Auth {
    fn client(&self) -> ApiClient {
        ApiClient::new(self.token.clone(), self.client_id.clone())
    }
}

pub struct Worker {
    pub cmd_tx: Sender<Cmd>,
    pub evt_rx: Receiver<Event>,
}

pub fn spawn(token: String, refresh_token: String, client_id: String) -> Worker {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (evt_tx, evt_rx) = channel::<Event>();
    let initial = Auth {
        token,
        refresh_token,
        client_id,
    };

    std::thread::Builder::new()
        .name("sunplug-poll".into())
        .spawn(move || {
            let mut auth = initial;
            loop {
                match cmd_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(Cmd::Fetch) => {
                        do_fetch(&auth, &evt_tx);
                    }
                    Ok(Cmd::SetAuth {
                        token,
                        refresh_token,
                        client_id,
                    }) => {
                        auth = Auth {
                            token,
                            refresh_token,
                            client_id,
                        };
                    }
                    Ok(Cmd::RefreshToken) => {
                        do_refresh(&mut auth, &evt_tx);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("启动轮询线程失败");

    Worker { cmd_tx, evt_rx }
}

fn do_fetch(auth: &Auth, evt_tx: &Sender<Event>) {
    if auth.token.trim().is_empty() {
        let _ = evt_tx.send(Event::FetchFailed {
            message: "未设置 Token".into(),
            auth_expired: false,
        });
        return;
    }

    // Token 过期则先自动刷新
    if !token::is_token_valid(&auth.token) {
        let mut auth = Auth {
            token: auth.token.clone(),
            refresh_token: auth.refresh_token.clone(),
            client_id: auth.client_id.clone(),
        };
        if do_refresh(&mut auth, evt_tx) {
            // 刷新成功后继续拉取（用新 token）
            let client = auth.client();
            fetch_with_client(&client, evt_tx);
            return;
        }
        let _ = evt_tx.send(Event::FetchFailed {
            message: "Token 已过期且自动刷新失败，请更新 Token".into(),
            auth_expired: true,
        });
        return;
    }

    let client = auth.client();
    fetch_with_client(&client, evt_tx);
}

fn fetch_with_client(client: &ApiClient, evt_tx: &Sender<Event>) {
    match client.fetch_all() {
        Ok(devices) => {
            let _ = evt_tx.send(Event::Fetched { devices });
        }
        Err(e) => {
            let _ = evt_tx.send(Event::FetchFailed {
                message: e.message,
                auth_expired: e.kind == ApiErrorKind::AuthExpired,
            });
        }
    }
}

/// 返回是否刷新成功
fn do_refresh(auth: &mut Auth, evt_tx: &Sender<Event>) -> bool {
    if auth.refresh_token.trim().is_empty() {
        let _ = evt_tx.send(Event::TokenRefreshFailed {
            message: "没有刷新令牌，请手动输入 Token".into(),
        });
        return false;
    }
    let client = auth.client();
    match client.refresh_token(&auth.refresh_token) {
        Ok((access, new_refresh)) => {
            auth.token = access.clone();
            if let Some(r) = new_refresh.clone() {
                auth.refresh_token = r;
            }
            let _ = evt_tx.send(Event::TokenRefreshed {
                access_token: access,
                refresh_token: new_refresh,
            });
            true
        }
        Err(e) => {
            let _ = evt_tx.send(Event::TokenRefreshFailed {
                message: e.message,
            });
            false
        }
    }
}
