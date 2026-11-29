//! Profiles available to the trusted local stdio host.
use super::{Error, RpcError, RpcServer};
use fliuno_config::{ModelEdit, ModelSettings, Provider, ReasoningEffort, Settings};
use fliuno_protocol::{
    ModelConnectionCheck, ModelConnectionCheckParams, ModelProfileDefault,
    ModelProfileEditGetParams, ModelProfileEditParams, ModelProfileEditView, ModelProfileEntry,
    ModelProfileList, ModelProfileSelectParams, ProviderModelListParams, ProviderModelPage,
};
use std::path::PathBuf;

pub(super) struct Catalog {
    path: PathBuf,
    active: Option<String>,
}

impl Catalog {
    fn model_for_lookup<'a>(
        &self,
        settings: &'a Settings,
        profile: Option<&str>,
    ) -> Result<&'a ModelSettings, Error> {
        if let Some(id) = profile.or(self.active.as_deref()) {
            settings.model_for_launch(Some(id)).map_err(Error::Invalid)
        } else {
            Ok(&settings.model)
        }
    }
}

impl RpcServer {
    /// The host supplies the trusted settings file. Wire requests only select a
    /// profile in that file. Other attached connections have no profile control.
    pub fn enable_local_model_profiles(&mut self, path: PathBuf, active: Option<String>) {
        self.model_profiles = Some(Catalog { path, active });
    }

    pub(super) fn local_model_config(&self) -> Result<&std::path::Path, RpcError> {
        Ok(&self.model_profile_catalog()?.path)
    }

    fn model_profile_catalog(&self) -> Result<&Catalog, RpcError> {
        self.model_profiles.as_ref().ok_or_else(|| RpcError {
            code: -32601,
            message: "Model profiles are unavailable on this connection".into(),
        })
    }

    fn active_model_profile(&self, profile: Option<String>) -> Result<ModelProfileEntry, RpcError> {
        let model = self
            .kernel()?
            .configured_model_capabilities()
            .ok_or_else(|| Error::Conflict("The active provider has no model identity".into()))?;
        Ok(ModelProfileEntry {
            profile,
            provider: model.provider,
            model: model.model,
            reasoning_effort: model.reasoning_effort,
        })
    }

    pub(super) fn list_model_profiles(&self) -> Result<ModelProfileList, RpcError> {
        let catalog = self.model_profile_catalog()?;
        let settings = Settings::load(&catalog.path).map_err(Error::Invalid)?;
        let active = self.active_model_profile(catalog.active.clone())?;
        let profiles = std::iter::once((None, &settings.model))
            .chain(
                settings
                    .models
                    .iter()
                    .map(|(id, model)| (Some(id.as_str()), model)),
            )
            .filter(|(_, model)| !matches!(model.provider, Provider::Demo))
            .map(|(id, model)| entry(id, model))
            .collect();
        Ok(ModelProfileList { active, profiles })
    }

    pub(super) fn check_provider_model(
        &self,
        params: ModelConnectionCheckParams,
    ) -> Result<ModelConnectionCheck, RpcError> {
        let catalog = self.model_profile_catalog()?;
        let settings = Settings::load(&catalog.path).map_err(Error::Invalid)?;
        let model = if params.base_profile {
            if params.profile.is_some() {
                return Err(Error::Invalid("Choose either profile or baseProfile".into()).into());
            }
            &settings.model
        } else {
            catalog.model_for_lookup(&settings, params.profile.as_deref())?
        };
        Ok(fliuno_providers::check_model_connection(model))
    }

    pub(super) fn discover_provider_models(
        &self,
        params: ProviderModelListParams,
    ) -> Result<ProviderModelPage, RpcError> {
        let catalog = self.model_profile_catalog()?;
        if params.base_profile && params.profile.is_some() {
            return Err(Error::Invalid("Choose either profile or baseProfile".into()).into());
        }
        let id = if params.base_profile {
            None
        } else {
            params.profile.as_deref().or(catalog.active.as_deref())
        };
        let listed = if let Some(expected) = params.revision {
            let (revision, model) =
                Settings::read_model_for_edit(&catalog.path, id).map_err(Error::Invalid)?;
            if revision != expected {
                return Err(Error::Conflict(
                    "Model configuration changed. Reload it and try again.".into(),
                )
                .into());
            }
            fliuno_providers::discover_models(&model, params.cursor.as_deref())
        } else {
            let settings = Settings::load(&catalog.path).map_err(Error::Invalid)?;
            let model = id
                .map_or(Ok(&settings.model), |id| settings.named_model(id))
                .map_err(Error::Invalid)?;
            fliuno_providers::discover_models(model, params.cursor.as_deref())
        };
        listed.map_err(|error| Error::Invalid(error).into())
    }

    pub(super) fn get_model_profile_edit(
        &self,
        profile: ModelProfileEditGetParams,
    ) -> Result<ModelProfileEditView, RpcError> {
        let catalog = self.model_profile_catalog()?;
        let id = profile.profile.as_deref();
        let (revision, model) =
            Settings::read_model_for_edit(&catalog.path, id).map_err(Error::Invalid)?;
        let discovered = profile
            .discover_reasoning
            .then(|| fliuno_providers::check_model_connection(&model).reasoning)
            .flatten();
        let mut view = edit_view(id, revision, model);
        if let Some(reasoning) = discovered {
            if let Some(advertised) = reasoning.advertised_efforts {
                view.configurable_efforts
                    .retain(|option| advertised.contains(option));
            } else if reasoning.supports_thinking == Some(false) {
                view.configurable_efforts.clear();
            }
        }
        Ok(view)
    }

    pub(super) fn save_model_profile_edit(
        &self,
        params: ModelProfileEditParams,
    ) -> Result<ModelProfileEditView, RpcError> {
        let catalog = self.model_profile_catalog()?;
        let id = params.profile.as_deref();
        let reasoning_effort: Option<ReasoningEffort> =
            serde_json::from_value(serde_json::json!(params.reasoning_effort))
                .map_err(|_| Error::Invalid("Unknown reasoning effort".into()))?;
        let (revision, model) = Settings::save_model_edit(
            &catalog.path,
            ModelEdit {
                profile: id,
                revision: &params.revision,
                model: &params.model,
                reasoning_effort,
            },
            fliuno_providers::validate_live_profile,
        )
        .map_err(Error::Invalid)?;
        Ok(edit_view(id, revision, model))
    }

    pub(super) fn get_default_model_profile(&self) -> Result<ModelProfileDefault, RpcError> {
        let catalog = self.model_profile_catalog()?;
        let settings = Settings::load(&catalog.path).map_err(Error::Invalid)?;
        Ok(ModelProfileDefault {
            profile: settings.workbench.model_profile,
        })
    }

    pub(super) fn set_default_model_profile(
        &self,
        selection: ModelProfileDefault,
    ) -> Result<ModelProfileDefault, RpcError> {
        let catalog = self.model_profile_catalog()?;
        Settings::save_default_model(
            &catalog.path,
            selection.profile.as_deref(),
            fliuno_providers::validate_live_profile,
        )
        .map_err(Error::Invalid)?;
        Ok(selection)
    }

    pub(super) fn select_model_profile(
        &mut self,
        params: ModelProfileSelectParams,
    ) -> Result<ModelProfileEntry, RpcError> {
        let profile = params.profile;
        let catalog = self.model_profile_catalog()?;
        if !params.reload && params.reasoning_override.is_none() && profile == catalog.active {
            return self.active_model_profile(profile);
        }
        let (revision, settings) =
            Settings::read_for_supplier_edit(&catalog.path).map_err(Error::Invalid)?;
        if params
            .settings_revision
            .is_some_and(|expected| expected != revision)
        {
            return Err(Error::Conflict(
                "Model configuration changed. Reopen the picker and try again.".into(),
            )
            .into());
        }
        let mut model = if let Some(id) = profile.as_deref() {
            settings
                .model_for_launch(Some(id))
                .map_err(Error::Invalid)?
                .clone()
        } else {
            settings.model
        };
        if let Some(effort) = params.reasoning_override {
            model.reasoning_effort = match effort.as_str() {
                "default" => None,
                _ => Some(
                    serde_json::from_value(serde_json::Value::String(effort))
                        .map_err(|_| Error::Invalid("Unknown reasoning effort".into()))?,
                ),
            };
            model.validate_reasoning_effort().map_err(Error::Invalid)?;
        }
        if matches!(model.provider, Provider::Demo) {
            return Err(Error::Invalid("Choose a configured live model".into()).into());
        }
        self.kernel()?.require_model_switch_ready()?;
        let (provider_name, provider) =
            fliuno_providers::from_settings(&model).map_err(Error::Invalid)?;
        self.kernel()?.replace_model_provider(provider)?;
        self.provider_name = provider_name;
        if let Some(catalog) = &mut self.model_profiles {
            catalog.active = profile.clone();
        }
        self.active_model_profile(profile)
    }
}

fn edit_view(id: Option<&str>, revision: String, model: ModelSettings) -> ModelProfileEditView {
    ModelProfileEditView {
        profile: entry(id, &model),
        revision,
        configurable_efforts: model
            .provider
            .reasoning_efforts()
            .iter()
            .copied()
            .map(ReasoningEffort::as_str)
            .map(str::to_owned)
            .collect(),
    }
}

fn entry(id: Option<&str>, model: &ModelSettings) -> ModelProfileEntry {
    ModelProfileEntry {
        profile: id.map(str::to_owned),
        provider: model.runtime_provider_name().to_owned(),
        model: model.name.clone().unwrap_or_default(),
        reasoning_effort: model
            .reasoning_effort
            .map(|effort| effort.as_str().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::rpc;
    use fliuno_core::Kernel;
    use serde_json::{Value, json};

    fn failure(server: &mut RpcServer, method: &str, params: Value) -> Value {
        let reply = server
            .handle_line(
                &json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string(),
            )
            .unwrap();
        assert!(reply.get("result").is_none(), "{reply}");
        reply["error"].clone()
    }

    #[test]
    fn edit_saves_separately_from_the_live_provider_and_stale_editors_cannot_write() {
        let root = std::env::temp_dir().join(format!("fliuno-edit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let config = root.join("config.toml");
        std::fs::write(root.join("fixture.key"), "fixture-key\n").unwrap();
        std::fs::write(
            &config,
            r#"
[model]
provider = "openai"
name = "before"
api_key_file = "fixture.key"
"#,
        )
        .unwrap();
        let (name, provider) =
            fliuno_providers::from_settings(&Settings::load(&config).unwrap().model).unwrap();
        let kernel = Kernel::in_memory(provider).unwrap();
        let mut server = RpcServer::with_provider(kernel, name);
        server.enable_local_model_profiles(config, None);
        let mut attached = server.attach_connection().unwrap();
        let initialize = json!({"protocolVersion":"0.1","clientName":"editor-test"});
        assert_eq!(
            rpc(&mut server, "initialize", initialize.clone())["capabilities"]["modelProfileEditing"],
            true
        );
        assert_eq!(
            rpc(&mut attached, "initialize", initialize)["capabilities"]["modelProfileEditing"],
            false
        );
        assert_eq!(
            failure(
                &mut attached,
                "modelProfiles/getEdit",
                json!({"profile":null})
            )["code"],
            -32601
        );
        let initial = rpc(
            &mut server,
            "modelProfiles/getEdit",
            json!({"profile":null}),
        );
        assert_eq!(initial["profile"]["model"], "before");
        assert!(!initial.to_string().contains("fixture.key"));
        let change = json!({"profile":null,"revision":initial["revision"],"model":"after","reasoningEffort":"high"});
        assert_eq!(
            failure(&mut attached, "modelProfiles/saveEdit", change.clone())["code"],
            -32601
        );
        let saved = rpc(&mut server, "modelProfiles/saveEdit", change.clone());
        assert_eq!(saved["profile"]["model"], "after");
        assert_ne!(saved["revision"], initial["revision"]);
        assert_eq!(
            rpc(&mut server, "modelProfiles/list", json!({}))["active"]["model"],
            "before"
        );
        assert!(
            failure(&mut server, "modelProfiles/saveEdit", change)["message"]
                .as_str()
                .unwrap()
                .contains("changed")
        );
        let current = rpc(
            &mut server,
            "modelProfiles/select",
            json!({"profile":null,"reload":true}),
        );
        assert_eq!(current["model"], "after");
        assert_eq!(current["reasoningEffort"], "high");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn base_connection_check_can_select_base_when_a_named_profile_is_active() {
        let root = std::env::temp_dir().join(format!("fliuno-check-base-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let config = root.join("config.toml");
        std::fs::write(
            &config,
            r#"
            [model]
            provider = "openai"
            protocol = "messages"
            name = "base"
            [models.named]
            provider = "openai"
            name = "named"
            api_key_file = "missing.key"
        "#,
        )
        .unwrap();
        let mut server = RpcServer::with_provider(
            Kernel::in_memory(Box::new(fliuno_core::DemoProvider)).unwrap(),
            "demo".into(),
        );
        server.enable_local_model_profiles(config, Some("named".into()));
        rpc(
            &mut server,
            "initialize",
            json!({"protocolVersion":"0.1","clientName":"check-test"}),
        );
        let active = rpc(&mut server, "models/check", json!({}));
        assert_eq!(active["configuration"], "ready");
        assert_eq!(active["credentials"], "unavailable");
        let base = rpc(&mut server, "models/check", json!({"baseProfile":true}));
        assert_eq!(base["configuration"], "invalid");
        assert_eq!(
            failure(
                &mut server,
                "models/check",
                json!({"baseProfile":true,"profile":"named"})
            )["code"],
            -32602
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn switches_only_local_configured_profiles_after_other_workspaces_settle() {
        let root =
            std::env::temp_dir().join(format!("fliuno-model-profiles-{}", uuid::Uuid::new_v4()));
        let original = root.join("original");
        let other = root.join("other");
        std::fs::create_dir_all(&original).unwrap();
        std::fs::create_dir(&other).unwrap();
        let config = root.join("config.toml");
        let settings = r#"
[model]
provider = "openai"
name = "default-model"
api_key_file = "valid.key"
[models.gemini]
provider = "gemini"
name = "alternate-model"
api_key_file = "valid.key"
[models.invalid]
provider = "openai"
name = "invalid-model"
api_key_file = "missing.key"
"#;
        std::fs::write(&config, settings).unwrap();
        std::fs::write(root.join("valid.key"), "test-key\n").unwrap();
        let settings = Settings::load(&config).unwrap();
        let (name, provider) = fliuno_providers::from_settings(&settings.model).unwrap();
        let kernel = Kernel::in_memory(provider).unwrap();
        let mut server = RpcServer::with_provider(kernel, name);
        server.enable_local_model_profiles(config.clone(), None);
        let initialize = json!({"protocolVersion":"0.1","clientName":"profile-contract-test"});
        let info = rpc(&mut server, "initialize", initialize.clone());
        assert_eq!(info["capabilities"]["modelProfiles"], true);
        assert_eq!(info["capabilities"]["modelProfileDefaults"], true);
        let mut attached = server.attach_connection().unwrap();
        rpc(&mut server, "workspace/open", json!({"root":original}));
        let task = {
            let mut kernel = server.kernel().unwrap();
            let workspace = kernel.open_workspace(other.to_str().unwrap()).unwrap();
            let session = kernel.create_session(&workspace.id).unwrap();
            kernel
                .create_task_with_key(&session.id, "pending elsewhere", None)
                .unwrap()
                .0
        };
        assert!(
            failure(
                &mut server,
                "modelProfiles/select",
                json!({"profile":"gemini"})
            )["message"]
                .as_str()
                .unwrap()
                .contains("existing model work")
        );
        failure(
            &mut server,
            "modelProfiles/select",
            json!({"profile":null,"reasoningOverride":"high"}),
        );
        let check = rpc(&mut server, "models/check", json!({"profile":"invalid"}));
        assert_eq!(check["configuration"], "ready");
        assert_eq!(check["credentials"], "unavailable");
        let list = rpc(&mut server, "modelProfiles/list", json!({}));
        assert_eq!(list["active"]["model"], "default-model");
        assert_eq!(
            rpc(&mut server, "task/get", json!({"taskId":task.id}))["status"],
            "running"
        );
        rpc(&mut server, "task/cancel", json!({"taskId":task.id}));
        failure(
            &mut server,
            "modelProfiles/select",
            json!({"profile":"invalid"}),
        );
        failure(
            &mut server,
            "modelProfiles/select",
            json!({"profile":"nonexistent"}),
        );
        assert_eq!(
            rpc(&mut server, "modelProfiles/list", json!({}))["active"]["model"],
            "default-model"
        );
        assert_eq!(
            rpc(&mut server, "modelProfiles/getDefault", json!({}))["profile"],
            Value::Null
        );
        failure(
            &mut server,
            "modelProfiles/setDefault",
            json!({"profile":"invalid"}),
        );
        assert_eq!(
            rpc(&mut server, "modelProfiles/getDefault", json!({}))["profile"],
            Value::Null
        );
        assert_eq!(
            rpc(
                &mut server,
                "modelProfiles/setDefault",
                json!({"profile":"gemini"})
            )["profile"],
            "gemini"
        );
        assert_eq!(
            rpc(&mut server, "modelProfiles/getDefault", json!({}))["profile"],
            "gemini"
        );
        assert_eq!(
            rpc(&mut server, "modelProfiles/list", json!({}))["active"]["model"],
            "default-model"
        );
        let selected = rpc(
            &mut server,
            "modelProfiles/select",
            json!({"profile":"gemini"}),
        );
        assert_eq!(
            selected,
            json!({"profile":"gemini", "provider":"gemini", "model":"alternate-model"})
        );
        failure(&mut server, "modelProfiles/select", json!({}));
        assert_eq!(
            rpc(&mut server, "modelProfiles/list", json!({}))["active"],
            selected
        );
        let observed = rpc(&mut attached, "initialize", initialize);
        assert_eq!(observed["capabilities"]["modelProfiles"], false);
        assert_eq!(observed["capabilities"]["modelProfileDefaults"], false);
        assert_eq!(
            failure(
                &mut attached,
                "modelProfiles/setDefault",
                json!({"profile":null})
            )["code"],
            -32601
        );
        assert_eq!(observed["capabilities"]["provider"], "gemini");
        assert_eq!(
            failure(&mut attached, "models/list", json!({}))["code"],
            -32601
        );
        assert_eq!(
            failure(&mut attached, "models/check", json!({}))["code"],
            -32601
        );
        assert_eq!(
            failure(&mut attached, "modelProfiles/list", json!({}))["code"],
            -32601
        );
        assert_eq!(
            failure(
                &mut attached,
                "modelProfiles/select",
                json!({"profile":null})
            )["code"],
            -32601
        );
        let selected = rpc(&mut server, "modelProfiles/select", json!({"profile":null}));
        assert_eq!(selected["profile"], Value::Null);
        assert_eq!(selected["model"], "default-model");
        let before = std::fs::read(&config).unwrap();
        let edit = rpc(
            &mut server,
            "modelProfiles/getEdit",
            json!({"profile":null}),
        );
        failure(
            &mut server,
            "modelProfiles/select",
            json!({"profile":null,"reasoningOverride":"high","settingsRevision":"stale"}),
        );
        assert_eq!(
            rpc(
                &mut server,
                "modelProfiles/select",
                json!({"profile":null,"reasoningOverride":"high","settingsRevision":edit["revision"]})
            )["reasoningEffort"],
            "high"
        );
        assert_eq!(
            rpc(&mut server, "modelProfiles/list", json!({}))["active"]["reasoningEffort"],
            "high"
        );
        assert_eq!(
            rpc(
                &mut server,
                "modelProfiles/select",
                json!({"profile":null,"reasoningOverride":"default"})
            )["reasoningEffort"],
            Value::Null
        );
        assert_eq!(std::fs::read(&config).unwrap(), before);
        drop(attached);
        drop(server);
        std::fs::remove_dir_all(root).unwrap();
    }
}
