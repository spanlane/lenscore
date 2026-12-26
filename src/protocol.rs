use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// Current wire and state protocol version for `lenscore`.
pub const PROTOCOL_VERSION: u32 = 1;

/// Rendering surface backing an inspected target or session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum SurfaceKind {
    BlitzDom,
    WebDom,
    /// Legacy wire alias retained for `v0.1.1` compatibility; prefer [`Self::CustomSurface`].
    GraphicsUi,
    /// Legacy wire alias retained for `v0.1.1` compatibility; prefer [`Self::EmbeddedInlay`].
    GraphicsUiInlay,
    CustomSurface,
    EmbeddedInlay,
    #[cfg_attr(feature = "serde", serde(other))]
    Unknown,
}

impl SurfaceKind {
    /// Returns a stable human-readable identifier for this surface kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BlitzDom => "blitz-dom",
            Self::WebDom => "web-dom",
            Self::GraphicsUi => "graphics-ui",
            Self::GraphicsUiInlay => "graphics-ui-inlay",
            Self::CustomSurface => "custom-surface",
            Self::EmbeddedInlay => "embedded-inlay",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for SurfaceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Axis-aligned rectangle in logical viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    /// Constructs a new rectangle.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` when all coordinates are finite and both dimensions are strictly positive.
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    /// Right edge (`x + width`).
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge (`y + height`).
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// Expands the rectangle by `padding` on all four sides, clamping resulting
    /// `width >= 1.0` and `height >= 1.0`.
    pub fn outset(&self, padding: f32) -> Rect {
        let p = if padding.is_finite() { padding } else { 0.0 };
        let raw_w = self.width + 2.0 * p;
        let raw_h = self.height + 2.0 * p;
        let width = if raw_w.is_finite() && raw_w >= 1.0 {
            raw_w
        } else {
            1.0
        };
        let height = if raw_h.is_finite() && raw_h >= 1.0 {
            raw_h
        } else {
            1.0
        };
        Rect {
            x: self.x - p,
            y: self.y - p,
            width,
            height,
        }
    }

    /// Computes the tight bounding union across valid rectangles, skipping any
    /// zero-area, negative-dimension, or non-finite entries (e.g. for `display: contents`
    /// containers).
    pub fn union_rects(iter: impl IntoIterator<Item = Rect>) -> Option<Rect> {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_right = f32::NEG_INFINITY;
        let mut max_bottom = f32::NEG_INFINITY;
        let mut found = false;

        for rect in iter {
            if !rect.is_valid() {
                continue;
            }
            let right = rect.x + rect.width;
            let bottom = rect.y + rect.height;
            if !right.is_finite() || !bottom.is_finite() {
                continue;
            }
            if rect.x < min_x {
                min_x = rect.x;
            }
            if rect.y < min_y {
                min_y = rect.y;
            }
            if right > max_right {
                max_right = right;
            }
            if bottom > max_bottom {
                max_bottom = bottom;
            }
            found = true;
        }

        if !found {
            return None;
        }

        let union = Rect::new(min_x, min_y, max_right - min_x, max_bottom - min_y);
        if union.is_valid() { Some(union) } else { None }
    }
}

/// Per-corner border radii in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct BorderRadii {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl BorderRadii {
    /// Zero corner radii on all four corners.
    pub const ZERO: Self = Self::uniform(0.0);

    /// Constructs radii from individual corners.
    pub const fn new(top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    /// Constructs uniform radii across all four corners.
    pub const fn uniform(r: f32) -> Self {
        Self {
            top_left: r,
            top_right: r,
            bottom_right: r,
            bottom_left: r,
        }
    }

    /// Clamps corner radii so they are non-negative, finite, and proportionally fit
    /// within `rect` without overlapping adjacent edges (per CSS Borders Level 3).
    pub fn clamped_for(&self, rect: Rect) -> Self {
        if !rect.is_valid() {
            return Self::ZERO;
        }

        let max_single = rect.width.min(rect.height);
        let sanitize = |r: f32| -> f32 {
            if r.is_finite() && r > 0.0 {
                if r > max_single { max_single } else { r }
            } else {
                0.0
            }
        };

        let tl = sanitize(self.top_left);
        let tr = sanitize(self.top_right);
        let br = sanitize(self.bottom_right);
        let bl = sanitize(self.bottom_left);

        let mut scale = 1.0_f32;
        let top = tl + tr;
        if top > rect.width && top > 0.0 {
            scale = scale.min(rect.width / top);
        }
        let bottom = bl + br;
        if bottom > rect.width && bottom > 0.0 {
            scale = scale.min(rect.width / bottom);
        }
        let left = tl + bl;
        if left > rect.height && left > 0.0 {
            scale = scale.min(rect.height / left);
        }
        let right = tr + br;
        if right > rect.height && right > 0.0 {
            scale = scale.min(rect.height / right);
        }

        Self {
            top_left: tl * scale,
            top_right: tr * scale,
            bottom_right: br * scale,
            bottom_left: bl * scale,
        }
    }
}

/// Source-code provenance for an inspected component or element.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct SourceLocation {
    pub file: String,
    pub line: u32,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub column: Option<u32>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub component_stack: Vec<String>,
}

/// Canonical description of an inspected UI target across any surface.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct TargetDescriptor {
    pub surface_id: String,
    pub surface_kind: SurfaceKind,
    pub node_id: u64,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub dom_id: Option<String>,
    pub tag: String,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub role: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub classes: Vec<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub text_preview: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub selector: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub ancestor_path: Vec<String>,
    pub bounds: Rect,
    #[cfg_attr(feature = "serde", serde(default))]
    pub border_radii: BorderRadii,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub inlay_slot_id: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub source_location: Option<SourceLocation>,
    /// Forward-compatible key-value extension metadata (Addendum #433).
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "BTreeMap::is_empty")
    )]
    pub metadata: BTreeMap<String, String>,
}

/// Author intent behind an annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum AnnotationIntent {
    Fix,
    Change,
    Question,
    Approve,
}

impl AnnotationIntent {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fix => "fix",
            Self::Change => "change",
            Self::Question => "question",
            Self::Approve => "approve",
        }
    }
}

impl fmt::Display for AnnotationIntent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Severity classification of an annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum AnnotationSeverity {
    Blocking,
    Important,
    Suggestion,
}

impl AnnotationSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blocking => "blocking",
            Self::Important => "important",
            Self::Suggestion => "suggestion",
        }
    }
}

impl fmt::Display for AnnotationSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lifecycle state of an annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum AnnotationStatus {
    Pending,
    Acknowledged,
    Resolved,
    Dismissed,
}

impl AnnotationStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Acknowledged => "acknowledged",
            Self::Resolved => "resolved",
            Self::Dismissed => "dismissed",
        }
    }
}

impl fmt::Display for AnnotationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Role of a participant authoring a thread message or resolving an annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum MessageRole {
    Human,
    Agent,
}

impl MessageRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }
}

impl fmt::Display for MessageRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single reply in an annotation's discussion thread.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct ThreadMessage {
    pub id: String,
    pub role: MessageRole,
    pub content: String,
    pub timestamp_ms: u64,
}

/// A pinned UI review annotation attached to a [`TargetDescriptor`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Annotation {
    pub id: String,
    pub session_id: String,
    pub target: TargetDescriptor,
    pub pin_offset: [f32; 2],
    pub comment: String,
    pub intent: AnnotationIntent,
    pub severity: AnnotationSeverity,
    pub status: AnnotationStatus,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub thread: Vec<ThreadMessage>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub screenshot_path: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub resolved_by: Option<MessageRole>,
}

impl Annotation {
    /// Validates basic annotation invariants (valid target bounds and non-empty comment).
    pub fn validate(&self) -> Result<(), LensError> {
        if !self.target.bounds.is_valid() {
            return Err(LensError::InvalidTargetBounds);
        }
        if self.comment.trim().is_empty() {
            return Err(LensError::EmptyComment);
        }
        Ok(())
    }

    /// Returns whether transitioning from the current `status` to `next` is permitted.
    ///
    /// Allowed transitions:
    /// - `Pending -> {Acknowledged, Resolved, Dismissed}`
    /// - `Acknowledged -> {Resolved, Dismissed, Pending}`
    /// - `Resolved -> {Pending}`
    /// - `Dismissed -> {Pending}`
    ///
    /// Same-state transitions are disallowed and return `false`.
    pub const fn can_transition_to(&self, next: AnnotationStatus) -> bool {
        use AnnotationStatus::{Acknowledged, Dismissed, Pending, Resolved};
        matches!(
            (self.status, next),
            (Pending, Acknowledged | Resolved | Dismissed)
                | (Acknowledged, Resolved | Dismissed | Pending)
                | (Resolved, Pending)
                | (Dismissed, Pending)
        )
    }

    /// Attempts to transition this annotation's lifecycle status.
    ///
    /// On success: updates `status` and `updated_at_ms`, sets `resolved_by = actor` when
    /// transitioning to [`AnnotationStatus::Resolved`], and clears `resolved_by = None`
    /// when reopening to [`AnnotationStatus::Pending`].
    ///
    /// On invalid transition: leaves the annotation unchanged and returns
    /// [`LensError::InvalidTransition`].
    pub fn transition_status(
        &mut self,
        next: AnnotationStatus,
        now_ms: u64,
        actor: Option<MessageRole>,
    ) -> Result<(), LensError> {
        if !self.can_transition_to(next) {
            return Err(LensError::InvalidTransition {
                from: self.status,
                to: next,
            });
        }

        self.status = next;
        self.updated_at_ms = now_ms;
        match next {
            AnnotationStatus::Resolved => {
                self.resolved_by = actor;
            }
            AnnotationStatus::Pending => {
                self.resolved_by = None;
            }
            AnnotationStatus::Acknowledged | AnnotationStatus::Dismissed => {}
        }
        Ok(())
    }
}

/// Lifecycle state of an inspection session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum SessionStatus {
    Active,
    Approved,
    Closed,
}

impl SessionStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Approved => "approved",
            Self::Closed => "closed",
        }
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Optional discovery pointer to an external host-control endpoint associated with
/// a Lens inspection session (for example, a native IPC bridge or CDP endpoint).
///
/// Lens itself does not synthesize user input; callers that need input synthesis
/// connect to the external endpoint advertised here.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct ControlEndpoint {
    pub kind: String,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub address: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub instance_id: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub renderer: Option<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub pid: Option<u32>,
}

/// Metadata for a Lens inspection session.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Session {
    pub id: String,
    pub title: String,
    pub surface_kind: SurfaceKind,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub host_pid: Option<u32>,
    pub url_or_window: String,
    pub status: SessionStatus,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub capabilities: Vec<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub control_endpoint: Option<ControlEndpoint>,
}

/// Versioned, sequenced wire envelope carrying a [`LensEvent`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct LensEventEnvelope {
    pub protocol_version: u32,
    pub sequence: u64,
    pub session_id: String,
    pub timestamp_ms: u64,
    pub event: LensEvent,
}

impl LensEventEnvelope {
    /// Creates an envelope stamped with [`PROTOCOL_VERSION`].
    pub fn new(sequence: u64, session_id: String, timestamp_ms: u64, event: LensEvent) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            sequence,
            session_id,
            timestamp_ms,
            event,
        }
    }
}

/// Domain events exchanged between Lens hosts, hubs, and clients.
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
pub enum LensEvent {
    SessionCreated(Session),
    SessionUpdated(Session),
    PickerModeChanged {
        enabled: bool,
    },
    TargetSelected {
        #[cfg_attr(
            feature = "serde",
            serde(default, skip_serializing_if = "Option::is_none")
        )]
        target: Option<TargetDescriptor>,
    },
    AnnotationCreated(Annotation),
    AnnotationUpdated(Annotation),
    AnnotationDeleted {
        annotation_id: String,
    },
    ThreadMessageAdded {
        annotation_id: String,
        message: ThreadMessage,
    },
}

/// Domain errors returned by `lenscore` validation and state transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LensError {
    InvalidTransition {
        from: AnnotationStatus,
        to: AnnotationStatus,
    },
    InvalidTargetBounds,
    EmptyComment,
}

impl fmt::Display for LensError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTransition { from, to } => {
                write!(f, "invalid annotation status transition: {from} -> {to}")
            }
            Self::InvalidTargetBounds => write!(f, "target bounds must be finite with positive area"),
            Self::EmptyComment => write!(f, "annotation comment must not be empty"),
        }
    }
}

impl core::error::Error for LensError {}
