//! The host owns each viewport. Built-ins and plugin adapters consult the same policy.
pub use nanobug_plugin_sdk::view::{ViewCapability, ViewContext, ViewGrant, ViewRequest};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ViewPolicy(pub ViewContext);

impl ViewPolicy {
    /// Determine the role from the complete frame, before snapshots and live bindings arrive.
    pub fn for_panel(
        document: &nanobug_plugin_sdk::panel::TextDocument,
        group_size: usize,
    ) -> Self {
        if group_size == 3 {
            Self(ViewContext::Merge)
        } else if document.snapshot.is_some() {
            Self(ViewContext::Diff)
        } else {
            Self(ViewContext::Embedded).for_presentation(&document.presentation)
        }
    }

    /// Legacy native panels carry alignment metadata instead of a declared view kind.
    pub fn for_presentation(
        self,
        presentation: &nanobug_plugin_sdk::panel::TextPresentation,
    ) -> Self {
        if !self.is_comparison()
            && (presentation.host_compare
                || presentation.scroll_group.is_some()
                || !presentation.rows.is_empty()
                || !presentation.row_spans.is_empty()
                || !presentation.marks.is_empty()
                || presentation.unchanged_folding.is_some())
        {
            Self(ViewContext::Diff)
        } else {
            self
        }
    }

    pub fn is_comparison(self) -> bool {
        self.0.is_comparison()
    }

    /// Query one requested feature without allocating on the text layout and drawing paths.
    pub fn allows(self, capability: ViewCapability) -> bool {
        use ViewCapability::*;
        use ViewContext::*;
        match capability {
            SyntaxHighlight | FilePreview => true,
            Diagnostics => matches!(self.0, Editor | Diff | Merge),
            Split | CustomScroll => self.0 == Editor,
            SoftWrap | Folding | ReplaceText => !self.is_comparison(),
            CompareText => self.is_comparison(),
        }
    }

    /// Existing provider contracts imply only their original features. Special comparison
    /// renderers always require a positive declaration, even from an authorized provider.
    pub fn permits(self, capability: ViewCapability, request: Option<&ViewRequest>) -> bool {
        self.allows(capability)
            && request.map_or(capability != ViewCapability::CompareText, |request| {
                request.contexts.contains(&self.0) && request.capabilities.contains(&capability)
            })
    }

    /// Only explicitly requested features can enter the grant.
    pub fn negotiate(self, request: &ViewRequest) -> Option<ViewGrant> {
        if !request.contexts.contains(&self.0) {
            return None;
        }
        let capabilities = request
            .capabilities
            .iter()
            .copied()
            .filter(|&feature| self.allows(feature))
            .collect::<std::collections::BTreeSet<_>>();
        (!capabilities.is_empty()).then_some(ViewGrant {
            context: self.0,
            capabilities,
        })
    }

    /// An ordinary file association cannot take over source rows in a comparison.
    pub(crate) fn accepts_surface(self, extension: &str, request: Option<&ViewRequest>) -> bool {
        use ViewCapability::*;
        let required = if crate::document::is_reserved_preview_extension(extension) {
            FilePreview
        } else if self.is_comparison() {
            CompareText
        } else {
            ReplaceText
        };
        self.permits(required, request)
    }
}

#[cfg(test)]
mod tests {
    use super::{ViewCapability::*, ViewContext::*, ViewPolicy, ViewRequest};

    #[test]
    fn comparison_layout_remains_host_owned_even_when_every_feature_is_requested() {
        let request = ViewRequest {
            contexts: [Editor, Preview, Embedded, Diff, Merge].into(),
            capabilities: [
                SyntaxHighlight,
                Diagnostics,
                Split,
                SoftWrap,
                Folding,
                CustomScroll,
                FilePreview,
                ReplaceText,
                CompareText,
            ]
            .into(),
        };
        for context in [Diff, Merge] {
            let grant = ViewPolicy(context).negotiate(&request).unwrap();
            assert_eq!(grant.context, context);
            assert_eq!(
                grant.capabilities,
                [SyntaxHighlight, Diagnostics, FilePreview, CompareText].into()
            );
        }
        let editor = ViewPolicy(Editor).negotiate(&request).unwrap();
        assert_eq!(
            editor.capabilities,
            [
                SyntaxHighlight,
                Diagnostics,
                Split,
                SoftWrap,
                Folding,
                CustomScroll,
                FilePreview,
                ReplaceText
            ]
            .into()
        );
        for context in [Preview, Embedded] {
            let grant = ViewPolicy(context).negotiate(&request).unwrap();
            assert_eq!(
                grant.capabilities,
                [SyntaxHighlight, SoftWrap, Folding, FilePreview, ReplaceText].into()
            );
        }
    }

    #[test]
    fn ordinary_replacement_does_not_imply_comparison_or_diagnostics() {
        let mut request = ViewRequest {
            contexts: [Editor, Diff].into(),
            capabilities: [ReplaceText, Split].into(),
        };
        assert!(ViewPolicy(Diff).negotiate(&request).is_none());
        request.capabilities.insert(CompareText);
        let grant = ViewPolicy(Diff).negotiate(&request).unwrap();
        assert_eq!(grant.capabilities, [CompareText].into());
        assert!(ViewPolicy(Merge).negotiate(&request).is_none());
        assert!(!ViewPolicy(Diff).accepts_surface("csv", None));
        assert!(ViewPolicy(Diff).accepts_surface("CSV", Some(&request)));
        assert!(ViewPolicy(Merge).accepts_surface("PnG", None));
    }
}
