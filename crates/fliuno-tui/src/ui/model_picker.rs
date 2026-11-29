use super::*;
use fliuno_protocol::{
    ModelCatalogAccess, ModelCatalogPreview, ModelCatalogStatus, ModelConfigurationStatus,
    ModelConnectionCheck, ModelConnectionCheckParams, ModelCredentialsStatus, ModelPresence,
    ModelProfileConnectionGetParams, ModelProfileConnectionTarget, ModelProfileConnectionView,
    ModelProfileDefault, ModelProfileEditGetParams, ModelProfileEditView, ModelProfileEntry,
    ModelProfileList, ModelProfileSelectParams,
};

pub(super) struct Picker {
    origin: CommandOrigin,
    supplier_settings: Option<Box<super::supplier_settings::Panel>>,
    profiles: Option<ModelProfileList>,
    default: Option<ModelProfileDefault>,
    saved: bool,
    language: Language,
    reasoning: bool,
    open_active_effort: bool,
    effort_loading: bool,
    effort: Option<(ModelProfileEditView, usize)>,
    editable: bool,
    connection_editable: bool,
    connection: Option<Box<super::model_connection::Panel>>,
    editor: Option<super::model_edit::Panel>,
    edit_saved: bool,
    index: usize,
    error: Option<String>,
    pending: Option<Option<String>>,
    checked: Option<(Option<String>, ModelConnectionCheck)>,
}

impl Picker {
    pub(super) fn new(origin: CommandOrigin, language: Language) -> Self {
        Self {
            origin,
            supplier_settings: None,
            profiles: None,
            default: None,
            saved: false,
            language,
            reasoning: false,
            open_active_effort: false,
            effort_loading: false,
            effort: None,
            editable: false,
            connection_editable: false,
            connection: None,
            editor: None,
            edit_saved: false,
            index: 0,
            error: None,
            pending: None,
            checked: None,
        }
    }

    pub(super) fn for_effort(origin: CommandOrigin, language: Language) -> Self {
        let mut picker = Self::new(origin, language);
        picker.open_active_effort = true;
        picker
    }

    pub(super) fn take_active_effort_request(&mut self) -> Option<Request> {
        if !std::mem::take(&mut self.open_active_effort) || !self.reasoning {
            return None;
        }
        let profiles = self.profiles.as_ref()?;
        let profile = profiles.profiles.get(self.index)?;
        self.effort_loading = true;
        Some(Request::EditModel(ModelProfileEditGetParams {
            profile: profile.profile.clone(),
            discover_reasoning: true,
        }))
    }

    pub(super) fn settings(origin: CommandOrigin, browse: bool, language: Language) -> Self {
        let mut picker = Self::new(origin, language);
        picker.supplier_settings = Some(Box::new(super::supplier_settings::Panel::new(
            browse, language,
        )));
        picker
    }

    pub(super) fn supplier_snapshot(&mut self, snapshot: fliuno_protocol::ModelSupplierSnapshot) {
        if let Some(panel) = &mut self.supplier_settings {
            panel.install(snapshot);
        }
    }

    pub(super) fn supplier_catalog(&mut self, preview: ModelCatalogPreview) {
        if let Some(panel) = &mut self.supplier_settings {
            panel.install_catalog(preview);
        }
    }

    pub(super) fn supplier_saved(&mut self) {
        if let Some(panel) = &mut self.supplier_settings {
            panel.saved();
        }
    }

    pub(super) fn install(
        &mut self,
        profiles: ModelProfileList,
        default: Option<ModelProfileDefault>,
        features: crate::service::ModelProfileFeatures,
    ) {
        self.default = default;
        self.editable = features.edit;
        self.reasoning = features.reasoning;
        self.connection_editable = features.connection;
        self.index = profiles
            .profiles
            .iter()
            .position(|entry| entry.profile == profiles.active.profile)
            .unwrap_or(0);
        self.profiles = Some(profiles);
        self.error = None;
    }

    pub(super) fn connection_opened(
        &mut self,
        target: ModelProfileConnectionTarget,
        view: ModelProfileConnectionView,
    ) {
        let panel = self
            .connection
            .get_or_insert_with(|| Box::new(super::model_connection::Panel::new(self.language)));
        panel.opened(target, view);
    }

    pub(super) fn connection_previewed(&mut self, preview: ModelCatalogPreview) {
        if let Some(panel) = &mut self.connection {
            panel.install_preview(preview);
        }
    }

    pub(super) fn connection_saved(&mut self, entry: ModelProfileEntry) {
        if let Some(profiles) = &mut self.profiles {
            if let Some(index) = profiles
                .profiles
                .iter()
                .position(|profile| profile.profile == entry.profile)
            {
                profiles.profiles[index] = entry;
                self.index = index;
            } else {
                self.index = profiles.profiles.len();
                profiles.profiles.push(entry);
            }
        }
        self.checked = None;
        self.connection = None;
        self.edit_saved = true;
    }

    pub(super) fn edit_opened(&mut self, view: ModelProfileEditView) {
        if std::mem::take(&mut self.effort_loading) {
            let live = self
                .profiles
                .as_ref()
                .map(|list| &list.active)
                .filter(|active| active.profile == view.profile.profile);
            let selected = live
                .unwrap_or(&view.profile)
                .reasoning_effort
                .as_deref()
                .and_then(|effort| {
                    view.configurable_efforts
                        .iter()
                        .position(|item| item == effort)
                })
                .map_or(0, |index| index + 1);
            self.effort = Some((view, selected));
        } else {
            self.editor = Some(super::model_edit::Panel::new(view, self.language));
        }
    }

    pub(super) fn edit_saved(&mut self, view: ModelProfileEditView) {
        if let Some(entry) = self
            .profiles
            .as_mut()
            .and_then(|profiles| profiles.profiles.get_mut(self.index))
        {
            *entry = view.profile;
        }
        self.checked = None;
        self.editor = None;
        self.edit_saved = true;
    }

    pub(super) fn catalog_page(&mut self, page: fliuno_protocol::ProviderModelPage) {
        if let Some(editor) = &mut self.editor {
            editor.install_page(page);
        }
    }

    pub(super) fn paste(&mut self, value: &str, busy: bool) {
        if let Some(panel) = &mut self.supplier_settings {
            panel.paste(value, busy);
        } else if let Some(panel) = &mut self.connection {
            panel.paste(value, busy);
        } else if let Some(editor) = &mut self.editor {
            editor.paste(value, busy);
        }
    }

    pub(super) fn title(&self) -> &'static str {
        if let Some(panel) = &self.supplier_settings {
            return panel.title();
        }
        if let Some(panel) = &self.connection {
            return panel.title();
        }
        if self.effort.is_some() {
            return self.language.text("Thinking depth", "思考强度");
        }
        self.editor.as_ref().map_or_else(
            || self.language.text("Switch model", "切换模型"),
            super::model_edit::Panel::title,
        )
    }

    pub(super) fn actions(&self) -> &'static str {
        if self.editing_suppliers() {
            ""
        } else if self.editor.is_some() || self.connection.is_some() {
            self.language.text("Esc Back", "Esc 返回")
        } else {
            self.language
                .text("↑/↓ Move  ·  Esc Back", "↑↓ 选择  ·  Esc 返回")
        }
    }

    pub(super) fn saved(&mut self, default: ModelProfileDefault) {
        self.default = Some(default);
        self.saved = true;
    }

    pub(super) fn checked(&mut self, profile: Option<String>, check: ModelConnectionCheck) {
        self.pending = None;
        self.checked = Some((profile, check));
    }

    pub(super) fn failed(&mut self, error: String) {
        self.effort_loading = false;
        if let Some(panel) = &mut self.supplier_settings {
            panel.failed(error);
            return;
        }
        if let Some(panel) = &mut self.connection {
            panel.failed(error);
            return;
        }
        if let Some(editor) = &mut self.editor {
            editor.failed(error);
            return;
        }
        self.pending = None;
        self.error = Some(error);
        self.saved = false;
    }

    fn status(&self) -> Option<String> {
        if self.effort_loading {
            return Some(
                self.language
                    .text(
                        "Checking available thinking levels…",
                        "正在查询可用的思考档位…",
                    )
                    .into(),
            );
        }
        if self.edit_saved {
            return Some(
                self.language
                    .text(
                        "Model settings saved. Press Enter to use them.",
                        "模型设置已保存，按 Enter 立即使用。",
                    )
                    .into(),
            );
        }
        if self.saved {
            return Some(
                self.language
                    .text(
                        "Default saved for next launch.",
                        "已设为下次启动时使用的模型。",
                    )
                    .into(),
            );
        }
        let profile = &self.profiles.as_ref()?.profiles.get(self.index)?.profile;
        if self.pending.as_ref() == Some(profile) {
            return Some(
                self.language
                    .text("Checking the model connection…", "正在检查模型连接…")
                    .into(),
            );
        }
        let (checked, status) = self.checked.as_ref()?;
        (checked == profile).then(|| describe_check(status, self.language))
    }

    pub(super) fn return_layer(&self) -> Layer {
        if self.origin == CommandOrigin::Workbench {
            Layer::None
        } else {
            Layer::Edit(Edit::Task)
        }
    }

    pub(super) fn editing_connection(&self) -> bool {
        self.connection.is_some()
    }

    pub(super) fn editing_suppliers(&self) -> bool {
        self.supplier_settings.is_some()
    }

    pub(super) fn preferred_height(&self) -> u16 {
        if let Some(panel) = &self.supplier_settings {
            return panel.preferred_height();
        }
        if let Some(panel) = &self.connection {
            return panel.preferred_height();
        }
        if let Some(editor) = &self.editor {
            return editor.preferred_height();
        }
        if let Some((view, _)) = &self.effort {
            return view.configurable_efforts.len().min(8) as u16 + 6;
        }
        let models = self
            .profiles
            .as_ref()
            .map_or(1, |list| list.profiles.len().clamp(1, 8));
        (models as u16
            + u16::from(self.editable)
            + u16::from(self.connection_editable)
            + if self.error.is_some() || self.status().is_some() {
                7
            } else {
                5
            })
        .max(7)
    }

    pub(super) fn draw(&self, frame: &mut Frame<'_>, body: Rect, palette: &Palette) {
        if let Some(panel) = &self.supplier_settings {
            panel.draw(frame, body, palette);
            return;
        }
        if let Some(panel) = &self.connection {
            panel.draw(frame, body, palette);
            return;
        }
        if let Some(editor) = &self.editor {
            editor.draw(frame, body, palette);
            return;
        }
        let language = self.language;
        if let Some((view, index)) = &self.effort {
            let [rows, footer] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).areas(body);
            let choices = std::iter::once(
                language
                    .text("Let the service choose", "由服务决定")
                    .to_owned(),
            )
            .chain(
                view.configurable_efforts
                    .iter()
                    .map(|effort| reasoning_label(language, effort)),
            )
            .collect();
            render_list(frame, rows, choices, *index, palette.choice);
            let hint = self.error.as_deref().unwrap_or(language.text(
                "Enter Apply until restart  ·  Esc Back",
                "Enter 本次运行生效  ·  Esc 返回",
            ));
            frame.render_widget(Paragraph::new(hint).wrap(Wrap { trim: true }), footer);
            return;
        }
        let Some(profiles) = &self.profiles else {
            let text = self
                .error
                .as_deref()
                .unwrap_or(language.text("Loading models…", "正在加载模型…"));
            render_text(frame, body, text, 0);
            return;
        };
        if profiles.profiles.is_empty() {
            let help = if self.connection_editable {
                language.text(
                    "No models yet. Ctrl+N Add one",
                    "还没有模型，按 Ctrl+N 添加",
                )
            } else {
                language.text(
                    "Set up a model in config.toml.",
                    "请先在 config.toml 里配置模型。",
                )
            };
            render_text(frame, body, help, 0);
            return;
        }
        let help = if self.default.is_some() {
            language.text(
                "Enter Use   F5 Check   Ctrl+S Set default",
                "Enter 使用   F5 检查连接   Ctrl+S 设为默认",
            )
        } else {
            language.text("Enter Use   F5 Check", "Enter 使用   F5 检查连接")
        };
        let mut lines = vec![Line::styled(help, palette.quiet)];
        if self.editable {
            let hint = if self.reasoning {
                language.text(
                    "F2 Edit model   F6 Thinking depth",
                    "F2 编辑模型   F6 切换思考强度",
                )
            } else {
                language.text("F2 Edit model", "F2 编辑模型")
            };
            lines.push(Line::styled(hint, palette.quiet));
        }
        if self.connection_editable {
            lines.push(Line::styled(
                language.text(
                    "F4 Connection   Ctrl+N Add model",
                    "F4 编辑连接   Ctrl+N 添加模型",
                ),
                palette.quiet,
            ));
        }
        if let Some(error) = &self.error {
            lines.push(Line::styled(error.as_str(), palette.status(Color::Red)));
        } else if let Some(status) = self.status() {
            lines.push(Line::styled(status, palette.label));
        }
        let hint = Paragraph::new(lines).wrap(Wrap { trim: true });
        let hint_height = (hint.line_count(body.width) as u16).min(body.height.saturating_sub(1));
        let [list, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(hint_height)]).areas(body);
        let labels = profiles
            .profiles
            .iter()
            .map(|entry| {
                let id = entry.profile.as_deref().unwrap_or("[model]");
                let active = profiles.active.profile == entry.profile;
                let default = self
                    .default
                    .as_ref()
                    .is_some_and(|default| default.profile == entry.profile);
                let pending = active && *entry != profiles.active;
                let role = match (active && !pending, default) {
                    (true, true) => language.text(" [now/default]", " [当前／默认]"),
                    (true, false) => language.text(" [now]", " [当前]"),
                    (false, true) => language.text(" [default]", " [默认]"),
                    _ => "",
                };
                let model = clean(&entry.model).replace('\n', " ");
                let effort = entry
                    .reasoning_effort
                    .as_deref()
                    .map_or_else(String::new, |effort| format!("  ·  {}", clean(effort)));
                // Keep the model ID visible on narrow terminals; the profile state still leads.
                let pending = if pending {
                    language.text(" [saved]", " [已保存]")
                } else {
                    ""
                };
                format!("{id}{role}{pending}  ·  {model}{effort}")
            })
            .collect();
        render_list(frame, list, labels, self.index, palette.choice);
        frame.render_widget(hint, footer);
    }
}

impl App {
    pub(super) fn model_picker_key(&mut self, key: KeyEvent, worker: &Worker) {
        let Layer::ModelPicker(picker) = &mut self.layer else {
            return;
        };
        if let Some(panel) = &mut picker.supplier_settings {
            if key.code == KeyCode::Esc {
                if !self.busy && panel.back() {
                    self.layer = picker.return_layer();
                }
            } else if let Some(request) = panel.key(key, self.busy)
                && !self.send(worker, request)
                && let Layer::ModelPicker(picker) = &mut self.layer
            {
                picker.failed("Connection worker unavailable".into());
            }
            return;
        }
        if let Some(panel) = &mut picker.connection {
            if key.code == KeyCode::Esc {
                if !self.busy && panel.back() {
                    picker.connection = None;
                }
            } else if let Some(request) = panel.key(key, self.busy)
                && !self.send(worker, request)
                && let Layer::ModelPicker(picker) = &mut self.layer
            {
                picker.failed("Connection worker unavailable".into());
            }
            return;
        }
        if let Some(editor) = &mut picker.editor {
            if key.code == KeyCode::Esc {
                if !self.busy && editor.back() {
                    picker.editor = None;
                }
            } else if let Some(request) = editor.key(key, self.busy)
                && !self.send(worker, request)
                && let Layer::ModelPicker(picker) = &mut self.layer
            {
                picker.failed("Connection worker unavailable".into());
            }
            return;
        }
        if let Some((view, index)) = &mut picker.effort {
            if self.busy || key.kind == KeyEventKind::Release {
                return;
            }
            step(key.code, index, view.configurable_efforts.len() + 1);
            if key.kind == KeyEventKind::Press {
                match key.code {
                    KeyCode::Esc => {
                        picker.effort = None;
                        picker.error = None;
                    }
                    KeyCode::Enter => {
                        let params = ModelProfileSelectParams {
                            profile: view.profile.profile.clone(),
                            reload: false,
                            settings_revision: Some(view.revision.clone()),
                            reasoning_override: Some(
                                index
                                    .checked_sub(1)
                                    .and_then(|index| view.configurable_efforts.get(index))
                                    .map_or("default", String::as_str)
                                    .into(),
                            ),
                        };
                        picker.error = None;
                        if !self.send(worker, Request::SelectModel(params))
                            && let Layer::ModelPicker(picker) = &mut self.layer
                        {
                            picker.failed(
                                self.language
                                    .text("Connection unavailable", "暂时连不上服务")
                                    .into(),
                            );
                        }
                    }
                    _ => (),
                }
            }
            return;
        }
        if key.code == KeyCode::Esc && (!self.busy || picker.pending.is_some()) {
            self.layer = picker.return_layer();
            return;
        }
        if self.busy && picker.pending.is_none() {
            return;
        }
        if !self.busy
            && picker.connection_editable
            && key.kind == KeyEventKind::Press
            && key.code == KeyCode::Char('n')
            && key.modifiers.contains(KeyModifiers::CONTROL)
        {
            picker.connection = Some(Box::new(super::model_connection::Panel::new(
                picker.language,
            )));
            picker.error = None;
            picker.edit_saved = false;
            picker.saved = false;
            return;
        }
        if let Some(profiles) = &picker.profiles {
            let before = picker.index;
            step(key.code, &mut picker.index, profiles.profiles.len());
            if before != picker.index {
                picker.error = None;
                picker.saved = false;
                picker.edit_saved = false;
            }
            if self.busy || key.kind != KeyEventKind::Press {
                return;
            }
            let Some(profile) = profiles.profiles.get(picker.index) else {
                return;
            };
            if key.code == KeyCode::F(4) && picker.connection_editable {
                picker.error = None;
                picker.saved = false;
                picker.edit_saved = false;
                let target = profile
                    .profile
                    .clone()
                    .map_or(ModelProfileConnectionTarget::Base, |profile| {
                        ModelProfileConnectionTarget::Existing { profile }
                    });
                if !self.send(
                    worker,
                    Request::OpenModelConnection(ModelProfileConnectionGetParams { target }),
                ) && let Layer::ModelPicker(picker) = &mut self.layer
                {
                    picker.failed("Connection worker unavailable".into());
                }
                return;
            }
            if (key.code == KeyCode::F(2) && picker.editable)
                || (key.code == KeyCode::F(6) && picker.reasoning)
            {
                picker.effort_loading = key.code == KeyCode::F(6);
                picker.error = None;
                picker.saved = false;
                picker.edit_saved = false;
                let params = ModelProfileEditGetParams {
                    profile: profile.profile.clone(),
                    discover_reasoning: picker.effort_loading,
                };
                if !self.send(worker, Request::EditModel(params))
                    && let Layer::ModelPicker(picker) = &mut self.layer
                {
                    picker.failed("Connection worker unavailable".into());
                }
                return;
            }
            if key.code == KeyCode::Char('s')
                && key.modifiers.contains(KeyModifiers::CONTROL)
                && picker.default.is_some()
            {
                picker.error = None;
                picker.saved = false;
                let default = ModelProfileDefault {
                    profile: profile.profile.clone(),
                };
                if !self.send(worker, Request::SaveModelDefault(default))
                    && let Layer::ModelPicker(picker) = &mut self.layer
                {
                    picker.failed("Connection worker unavailable".into());
                }
                return;
            }
            if key.code == KeyCode::F(5) {
                picker.error = None;
                picker.saved = false;
                let id = profile.profile.clone();
                let params = ModelConnectionCheckParams {
                    base_profile: id.is_none(),
                    profile: id.clone(),
                };
                let sent = self.send(worker, Request::CheckModel(params));
                if let Layer::ModelPicker(picker) = &mut self.layer {
                    if sent {
                        picker.pending = Some(id);
                    } else {
                        picker.failed("Connection worker unavailable".into());
                    }
                }
                return;
            }
            if key.code == KeyCode::Enter {
                picker.error = None;
                let params = ModelProfileSelectParams {
                    profile: profile.profile.clone(),
                    reload: profile.profile == profiles.active.profile,
                    reasoning_override: None,
                    settings_revision: None,
                };
                if !self.send(worker, Request::SelectModel(params))
                    && let Layer::ModelPicker(picker) = &mut self.layer
                {
                    picker.error = Some("Connection worker unavailable".into());
                }
            }
        }
    }
}

pub(super) fn reasoning_label(language: Language, effort: &str) -> String {
    let translated = match effort {
        "none" => "不启用",
        "minimal" => "极低",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "很高",
        "max" => "最高",
        _ => return clean(effort),
    };
    match language {
        Language::English => clean(effort),
        Language::SimplifiedChinese => format!("{translated} ({effort})"),
    }
}

fn describe_check(check: &ModelConnectionCheck, language: Language) -> String {
    if check.configuration == ModelConfigurationStatus::Invalid {
        return check
            .configuration_issue
            .as_deref()
            .map(clean)
            .unwrap_or_else(|| {
                language
                    .text("Invalid model configuration", "模型配置有误")
                    .into()
            });
    }
    if check.credentials == ModelCredentialsStatus::Unavailable {
        return language
            .text(
                "Cannot read the configured API key.",
                "读取不了已配置的 API 密钥。",
            )
            .into();
    }
    if check.catalog_access == ModelCatalogAccess::Unauthorized {
        return language
            .text(
                "API key rejected by the model catalog.",
                "服务拒绝了 API 密钥，请检查是否填对。",
            )
            .into();
    }
    if check.catalog_access == ModelCatalogAccess::Forbidden {
        return language
            .text(
                "The API key cannot access the model catalog.",
                "这条密钥没有查看模型列表的权限。",
            )
            .into();
    }
    match (check.catalog, check.model_presence) {
        (ModelCatalogStatus::Available, ModelPresence::Present) => language.text(
            "Catalog reachable. This model is listed.",
            "连接正常，列表中有这个模型。",
        ),
        (ModelCatalogStatus::Available, ModelPresence::NotListed) => language.text(
            "Catalog reachable. This model was not listed.",
            "连接正常，但列表中没找到这个模型。",
        ),
        (ModelCatalogStatus::Available, ModelPresence::Incomplete) => language.text(
            "Catalog reachable. Model presence could not be confirmed.",
            "能连上服务，但还不能确认这个模型是否可用。",
        ),
        (ModelCatalogStatus::Available, _) => language.text(
            "Catalog reachable. No model ID configured.",
            "连接正常，还没填写模型 ID。",
        ),
        (ModelCatalogStatus::Unavailable, _) => language.text(
            "This endpoint does not expose a model catalog.",
            "这个地址没有提供模型列表。",
        ),
        (ModelCatalogStatus::TimedOut, _) => {
            language.text("Model catalog timed out.", "获取模型列表超时了。")
        }
        (ModelCatalogStatus::InvalidResponse, _) => language.text(
            "The model catalog returned an invalid response.",
            "服务返回的模型列表格式不正确。",
        ),
        _ => language.text(
            "Could not reach the model catalog.",
            "暂时无法获取模型列表。",
        ),
    }
    .into()
}
