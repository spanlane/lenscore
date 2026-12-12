use alloc::string::String;
use core::fmt::Write;

use crate::protocol::{Annotation, TargetDescriptor};

impl TargetDescriptor {
    /// Renders a deterministic Markdown summary of this inspected target.
    pub fn format_markdown(&self) -> String {
        let mut out = String::new();

        // Primary tag / DOM id / classes / role line.
        let _ = write!(out, "- **Target**: `<{}>`", self.tag);
        if let Some(dom_id) = &self.dom_id
            && !dom_id.is_empty()
        {
            let _ = write!(out, " (`#{dom_id}`)");
        }
        if !self.classes.is_empty() {
            let _ = write!(out, " `");
            for class in &self.classes {
                let _ = write!(out, ".{class}");
            }
            let _ = write!(out, "`");
        }
        if let Some(role) = &self.role
            && !role.is_empty()
        {
            let _ = write!(out, " [role=`{role}`]");
        }
        out.push('\n');

        if let Some(selector) = &self.selector
            && !selector.is_empty()
        {
            let _ = writeln!(out, "- **Selector**: `{selector}`");
        }

        if !self.ancestor_path.is_empty() {
            let _ = write!(out, "- **Ancestors**: ");
            for (idx, ancestor) in self.ancestor_path.iter().enumerate() {
                if idx > 0 {
                    out.push_str(" > ");
                }
                let _ = write!(out, "`{ancestor}`");
            }
            out.push('\n');
        }

        if let Some(text) = &self.text_preview
            && !text.is_empty()
        {
            let _ = writeln!(out, "- **Text**: \"{text}\"");
        }

        let _ = write!(
            out,
            "- **Surface**: `{}` (`{}`, node `{}`)",
            self.surface_kind, self.surface_id, self.node_id
        );
        if let Some(slot) = &self.inlay_slot_id
            && !slot.is_empty()
        {
            let _ = write!(out, " [inlay=`{slot}`]");
        }
        out.push('\n');

        let _ = writeln!(
            out,
            "- **Bounds**: `x={:.2}, y={:.2}, w={:.2}, h={:.2}`",
            self.bounds.x, self.bounds.y, self.bounds.width, self.bounds.height
        );

        if let Some(source) = &self.source_location {
            match source.column {
                Some(col) => {
                    let _ = writeln!(out, "- **Source**: `{}:{}:{}`", source.file, source.line, col);
                }
                None => {
                    let _ = writeln!(out, "- **Source**: `{}:{}`", source.file, source.line);
                }
            }
            if !source.component_stack.is_empty() {
                let _ = write!(out, "- **Components**: ");
                for (idx, comp) in source.component_stack.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(" > ");
                    }
                    let _ = write!(out, "`{comp}`");
                }
                out.push('\n');
            }
        }

        if !self.metadata.is_empty() {
            out.push_str("- **Metadata**:\n");
            for (key, value) in &self.metadata {
                let _ = writeln!(out, "  - `{key}`: `{value}`");
            }
        }

        out
    }
}

impl Annotation {
    /// Renders a deterministic Markdown report for this annotation, including its
    /// target block, optional screenshot path, and discussion thread.
    pub fn format_markdown(&self) -> String {
        let mut out = String::new();

        let _ = writeln!(
            out,
            "### [{}] ({} / {}) `{}`",
            self.status, self.intent, self.severity, self.id
        );
        out.push('\n');
        let _ = writeln!(out, "{}", self.comment);
        out.push('\n');

        out.push_str("#### Target\n");
        out.push_str(&self.target.format_markdown());

        if let Some(path) = &self.screenshot_path
            && !path.is_empty()
        {
            let _ = writeln!(out, "- **Screenshot**: `{path}`");
        }

        if let Some(role) = self.resolved_by {
            let _ = writeln!(out, "- **Resolved By**: `{role}`");
        }

        if !self.thread.is_empty() {
            out.push_str("\n#### Thread\n");
            for msg in &self.thread {
                let _ = writeln!(
                    out,
                    "- **{}** (`{}` @ {}ms): {}",
                    msg.role, msg.id, msg.timestamp_ms, msg.content
                );
            }
        }

        out
    }
}
