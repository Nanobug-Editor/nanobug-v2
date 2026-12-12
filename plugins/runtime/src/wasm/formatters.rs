//! Preserve awaited whole-document formatting for guests predating offline WASM formatting.
//! Only adapters bundled at build time can run here. Normal tools go through host authorization.
use super::*;
use nanobug_plugin_sdk::{Edit, Service, ServiceRequest, ServiceResult};

const ADAPTERS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/formatters.rs"));

/// Complete the old guest's continuation inside the same isolated worker and format request.
pub(super) fn call(
    engine: &Engine,
    guest: &mut Guest,
    input: &Input,
    fuel: u64,
) -> Result<nanobug_plugin_sdk::Output> {
    let output = guest.call(input, fuel)?;
    if !output.await_service
        || !matches!(
            input.event,
            PluginEvent::Format {
                selection: None,
                ..
            }
        )
    {
        return Ok(output);
    }
    let [
        ServiceRequest {
            token,
            operation: Service::FormatLanguage { tool },
        },
    ] = output.services.as_slice()
    else {
        return Ok(output);
    };
    if input.legacy_fields.get("archive_offline").and_then(serde_json::Value::as_str) != Some(tool) {
        return Ok(output);
    }
    let Some((_, bytes)) = ADAPTERS.iter().find(|(name, _)| *name == tool) else {
        return Ok(output);
    };
    let document = input.document.as_ref().context("Missing formatter input")?;
    let module = validate(Module::new(engine, *bytes).map_err(anyhow::Error::from)?)?;
    let mut formatter = Guest::new(engine, &module, BUSINESS_FUEL, MEMORY)?;
    let result = formatter.call(input, BUSINESS_FUEL)?;
    let value = match (result.format_error, result.edits.as_slice()) {
        (Some(message), _) => Err(message),
        (None, []) => Ok(document.text.clone().into()),
        (
            None,
            [
                Edit {
                    start: 0,
                    end,
                    text,
                },
            ],
        ) if *end == document.text.len() && text.len() <= MAX_DOCUMENT_BYTES => {
            Ok(text.clone().into())
        }
        _ => anyhow::bail!("Invalid whole-document formatter response"),
    };
    let mut continuation = input.clone();
    continuation.event = PluginEvent::ServiceResult {
        result: ServiceResult {
            token: *token,
            value,
        },
    };
    guest.call(&continuation, BUSINESS_FUEL)
}
