use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::protocol::{PROTOCOL_VERSION, Rect, TargetDescriptor};

#[cfg(feature = "serde")]
const fn is_false(v: &bool) -> bool {
    !*v
}

#[cfg(feature = "serde")]
const fn default_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

/// Correlated inspection and capture command sent from a hub or client to a live Lens target.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "type",
        content = "payload",
        rename_all = "camelCase",
        rename_all_fields = "camelCase"
    )
)]
pub enum LensCommand {
    /// Captures a structural snapshot of the inspectable UI tree.
    InspectTree {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        root_node_id: Option<u64>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        surface_id: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        max_depth: Option<u32>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        max_nodes: Option<u32>,
    },
    /// Queries inspectable targets matching optional selector, text, role, tag, or surface filters.
    QueryTargets {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        selector: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        text: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        role: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        tag: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        surface_id: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        limit: Option<u32>,
    },
    /// Resolves the topmost inspectable target at logical viewport coordinates `(x, y)`.
    HitTest { x: f32, y: f32 },
    /// Highlights a target node in the live overlay, or clears the highlight when `node_id` is `None`.
    Highlight {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        node_id: Option<u64>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        surface_id: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        inlay_slot_id: Option<String>,
    },
    /// Selects a target node in the inspector, or clears selection when `node_id` is `None`.
    SelectTarget {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        node_id: Option<u64>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        surface_id: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        inlay_slot_id: Option<String>,
    },
    /// Requests a PNG screenshot capture of the viewport, a target node, an inlay slot, or a clip rect.
    Capture {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        node_id: Option<u64>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        surface_id: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        inlay_slot_id: Option<String>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        clip: Option<Rect>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
        include_overlay: bool,
    },
}

/// Versioned, request-correlated wire envelope carrying a [`LensCommand`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct LensCommandEnvelope {
    #[cfg_attr(feature = "serde", serde(default = "default_protocol_version"))]
    pub protocol_version: u32,
    pub request_id: String,
    pub session_id: String,
    #[cfg_attr(feature = "serde", serde(default))]
    pub timestamp_ms: u64,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub timeout_ms: Option<u64>,
    pub command: LensCommand,
}

impl LensCommandEnvelope {
    /// Creates a command envelope stamped with [`PROTOCOL_VERSION`].
    pub fn new(
        request_id: String,
        session_id: String,
        timestamp_ms: u64,
        timeout_ms: Option<u64>,
        command: LensCommand,
    ) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            request_id,
            session_id,
            timestamp_ms,
            timeout_ms,
            command,
        }
    }
}

/// Recursive node snapshot returned by [`LensCommand::InspectTree`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct TreeNodeSnapshot {
    pub target: TargetDescriptor,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub children: Vec<TreeNodeSnapshot>,
}

impl TreeNodeSnapshot {
    /// Creates a tree snapshot node with the given target descriptor and children.
    pub fn new(target: TargetDescriptor, children: Vec<TreeNodeSnapshot>) -> Self {
        Self { target, children }
    }
}

/// Reference to a persisted PNG capture artifact stored by a Lens hub.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct CaptureArtifactRef {
    pub artifact_id: String,
    pub file_path: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

/// Structured error classification for a failed [`LensCommand`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum LensCommandErrorCode {
    Unsupported,
    NotFound,
    InvalidParams,
    Busy,
    Timeout,
    Disconnected,
    Internal,
    #[cfg_attr(feature = "serde", serde(other))]
    Unknown,
}

impl LensCommandErrorCode {
    /// Returns a stable human-readable identifier for this error code.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::NotFound => "not-found",
            Self::InvalidParams => "invalid-params",
            Self::Busy => "busy",
            Self::Timeout => "timeout",
            Self::Disconnected => "disconnected",
            Self::Internal => "internal",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for LensCommandErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Structured error returned inside a failed [`LensCommandResult`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct LensCommandError {
    pub code: LensCommandErrorCode,
    pub message: String,
}

impl LensCommandError {
    /// Constructs a new command error.
    pub fn new(code: LensCommandErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for LensCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl core::error::Error for LensCommandError {}

/// Successful result payload returned by a [`LensCommand`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "type",
        content = "payload",
        rename_all = "camelCase",
        rename_all_fields = "camelCase"
    )
)]
pub enum LensCommandPayload {
    Tree {
        roots: Vec<TreeNodeSnapshot>,
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
        truncated: bool,
    },
    Targets {
        targets: Vec<TargetDescriptor>,
    },
    Hit {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        target: Option<TargetDescriptor>,
    },
    Highlight {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        target: Option<TargetDescriptor>,
    },
    Selection {
        #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
        target: Option<TargetDescriptor>,
    },
    Capture(CaptureArtifactRef),
}

/// Request-correlated response envelope returned for a [`LensCommandEnvelope`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct LensCommandResult {
    #[cfg_attr(feature = "serde", serde(default = "default_protocol_version"))]
    pub protocol_version: u32,
    pub request_id: String,
    pub session_id: String,
    #[cfg_attr(feature = "serde", serde(default))]
    pub timestamp_ms: u64,
    pub ok: bool,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub payload: Option<LensCommandPayload>,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub error: Option<LensCommandError>,
}

impl LensCommandResult {
    /// Creates a successful command result stamped with [`PROTOCOL_VERSION`].
    pub fn ok(
        request_id: String,
        session_id: String,
        timestamp_ms: u64,
        payload: LensCommandPayload,
    ) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            request_id,
            session_id,
            timestamp_ms,
            ok: true,
            payload: Some(payload),
            error: None,
        }
    }

    /// Creates a failed command result stamped with [`PROTOCOL_VERSION`].
    pub fn err(
        request_id: String,
        session_id: String,
        timestamp_ms: u64,
        error: LensCommandError,
    ) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            request_id,
            session_id,
            timestamp_ms,
            ok: false,
            payload: None,
            error: Some(error),
        }
    }
}
