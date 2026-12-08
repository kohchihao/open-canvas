//! OpenCanvas agents: the socket protocol the running app speaks (`proto`), the tools it offers
//! (`tools`), a client (`client`), and with the `cli` feature the `ocanvas` binary's MCP server.

pub mod client;
pub mod proto;
pub mod tools;

#[cfg(feature = "cli")]
pub mod mcp;
