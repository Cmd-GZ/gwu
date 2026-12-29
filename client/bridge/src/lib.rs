//! 只有此适配层同时依赖 Godot 与本地房间库。
//! Godot 对象留在主线程，注册表和借用它的会话只存在于工作线程。
use godot::prelude::*;
use gwu_protocol::{Reply, Request};
use gwu_roomserver::{EXAMPLE_PACK, LocalSession, local_modules};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

struct GwuBridge;

#[gdextension]
unsafe impl ExtensionLibrary for GwuBridge {}

struct Connection {
    requests: Sender<String>,
    replies: Receiver<String>,
    worker: JoinHandle<()>,
}

fn reject(reason: String) -> String {
    serde_json::to_string(&Reply::Rejected { reason }).expect("错误消息可序列化")
}

fn serve(
    functions: &str,
    requests: Receiver<String>,
    replies: &Sender<String>,
) -> Result<(), String> {
    let registry = local_modules(functions)?;
    let mut session = LocalSession::new(&registry)?;
    for message in requests {
        let result = serde_json::from_str::<Request>(&message)
            .map_err(|e| format!("请求格式错误，{e}"))
            .and_then(|request| session.handle(request));
        let reply = result.unwrap_or_else(|reason| Reply::Rejected { reason });
        if replies
            .send(serde_json::to_string(&reply).map_err(|e| e.to_string())?)
            .is_err()
        {
            break;
        }
    }
    Ok(())
}

impl Connection {
    fn start(pack: String) -> Result<Self, String> {
        let (requests, input) = mpsc::channel();
        let (output, replies) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("gwu-local".into())
            .spawn(move || {
                let functions = if pack.is_empty() { EXAMPLE_PACK } else { &pack };
                if let Err(reason) = serve(functions, input, &output) {
                    let _ = output.send(reject(reason));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            requests,
            replies,
            worker,
        })
    }

    fn close(self) {
        drop(self.requests);
        drop(self.replies);
        let _ = self.worker.join();
    }
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
struct GwuLocal {
    connection: Option<Connection>,
}

#[godot_api]
impl GwuLocal {
    #[func]
    fn open(&mut self, pack_json: GString) -> GString {
        self.close();
        match Connection::start(pack_json.to_string()) {
            Ok(connection) => {
                self.connection = Some(connection);
                GString::new()
            }
            Err(error) => error.as_str().into(),
        }
    }

    #[func]
    fn request(&self, text: GString) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|c| c.requests.send(text.to_string()).is_ok())
    }

    #[func]
    fn poll(&self) -> GString {
        let Some(connection) = &self.connection else {
            return GString::new();
        };
        match connection.replies.try_recv() {
            Ok(message) => message.as_str().into(),
            Err(TryRecvError::Empty) => GString::new(),
            Err(TryRecvError::Disconnected) => reject("本地房间已关闭".into()).as_str().into(),
        }
    }

    #[func]
    fn close(&mut self) {
        if let Some(connection) = self.connection.take() {
            connection.close();
        }
    }
}

impl Drop for GwuLocal {
    fn drop(&mut self) {
        self.close();
    }
}
