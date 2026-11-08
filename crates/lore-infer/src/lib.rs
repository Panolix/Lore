//! Managed llama.cpp inference. The server is a child process owned by the
//! caller and killed on drop; there is no daemon and no system service.

pub mod server;

pub use server::{InferError, LlamaServer, Mode, Router, ServerOptions, default_llama_server};
