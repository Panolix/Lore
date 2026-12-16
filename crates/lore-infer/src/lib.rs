//! Managed llama.cpp inference. The server is a child process owned by the
//! caller and killed on drop; there is no daemon and no system service.

pub mod server;

pub use server::{
    InferError, JobGuard, LlamaServer, Mode, Router, ServerOptions, attach_job_object,
    configure_child_process, default_llama_server,
};
