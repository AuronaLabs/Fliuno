use super::*;
use std::cell::Cell;

const PRESETS: [(Option<ModelSupplierPreset>, &str); 4] = [
    (Some(ModelSupplierPreset::OpenAi), "OpenAI"),
    (Some(ModelSupplierPreset::Anthropic), "Anthropic"),
    (Some(ModelSupplierPreset::Gemini), "Google Gemini"),
    (Some(ModelSupplierPreset::Custom), "Custom Base URL"),
];

fn preset_root(index: usize) -> Option<&'static str> {
    use fliuno_config::SupplierPreset;
    match PRESETS[index].0 {
        Some(ModelSupplierPreset::OpenAi) => SupplierPreset::OpenAi.default_root(),
        Some(ModelSupplierPreset::Anthropic) => SupplierPreset::Anthropic.default_root(),
        Some(ModelSupplierPreset::Gemini) => SupplierPreset::Gemini.default_root(),
        _ => None,
    }
}

fn text_input(input: &mut Editor, event: KeyEvent, limit: usize) {
    if let KeyCode::Char(ch) = event.code {
        if !ch.is_control()
            && !event
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            let _ = input.insert(ch.encode_utf8(&mut [0; 4]), limit);
        }
    } else {
        input.key(event.code);
    }
}

fn editor(initial: &str, limit: usize) -> Editor {
    let mut field = Editor::default();
    let _ = field.insert(initial, limit);
    field
}

fn input(
    frame: &mut Frame<'_>,
    area: Rect,
    palette: &Palette,
    label: &str,
    value: &Editor,
    placeholder: &str,
) {
    let [heading, field, _] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    frame.render_widget(Line::styled(label, palette.label), heading);
    draw_field(frame, field, value, placeholder, palette);
}

fn choices(
    frame: &mut Frame<'_>,
    area: Rect,
    palette: &Palette,
    label: &str,
    entries: Vec<String>,
    index: usize,
) {
    let [heading, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(area);
    frame.render_widget(Line::styled(label, palette.label), heading);
    render_list(frame, list, entries, index, palette.choice);
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Auth {
    Keep,
    Managed,
    File,
    None,
}

impl Auth {
    fn label(self, language: Language) -> &'static str {
        match self {
            Self::Keep => language.text("Keep existing credential settings", "保留现有凭据设置"),
            Self::Managed => language.text("Enter API key", "输入 API 密钥"),
            Self::File => language.text("Read from API key file", "从文件读取 API 密钥"),
            Self::None => language.text("No API key (loopback only)", "无 API 密钥（仅回环地址）"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SupplierStep {
    Name,
    Preset,
    BaseUrl,
    Auth,
    Credential,
    Review,
}

pub(super) struct Supplier {
    original: Option<ModelSupplierEntry>,
    step: SupplierStep,
    id: Editor,
    base: Editor,
    preset: usize,
    auth: Auth,
    key_file: Editor,
    key: Zeroizing<String>,
    review: ReviewScroll,
}

impl Supplier {
    pub fn new(original: Option<&ModelSupplierEntry>) -> Self {
        let preset = original.map_or(0, |entry| {
            PRESETS
                .iter()
                .position(|(preset, _)| *preset == entry.preset)
                .unwrap_or(3)
        });
        let endpoint = original.map_or("", |entry| entry.base_url.as_str());
        Self {
            original: original.cloned(),
            step: if original.is_some() {
                SupplierStep::Preset
            } else {
                SupplierStep::Name
            },
            id: editor(original.map_or("", |entry| &entry.id), 48),
            base: editor(
                if preset_root(preset) == Some(endpoint) {
                    ""
                } else {
                    endpoint
                },
                4096,
            ),
            preset,
            auth: if original.is_some() {
                Auth::Keep
            } else {
                Auth::Managed
            },
            key_file: Editor::default(),
            key: Zeroizing::new(String::new()),
            review: ReviewScroll::default(),
        }
    }

    fn root(&self) -> Option<&str> {
        let value = self.base.text().trim();
        if value.is_empty() {
            preset_root(self.preset)
        } else {
            Some(value)
        }
    }

    fn auths(&self) -> Vec<Auth> {
        let mut options = Vec::with_capacity(4);
        if self.original.as_ref().is_some_and(|entry| {
            entry.credential != ModelProfileCredentialStatus::Unconfigured
                && self
                    .root()
                    .and_then(|root| provider_api_root(root).ok())
                    .is_some_and(|root| root.as_str() == entry.base_url)
        }) {
            options.push(Auth::Keep);
        }
        options.extend([Auth::Managed, Auth::File]);
        if self
            .root()
            .and_then(|root| provider_api_root(root).ok())
            .is_some_and(|url| is_local_provider_root(&url))
        {
            options.push(Auth::None);
        }
        options
    }

    pub fn reviewing(&self) -> bool {
        self.step == SupplierStep::Review
    }

    pub fn back(&mut self) -> bool {
        self.review.reset();
        self.step = match self.step {
            SupplierStep::Name => return true,
            SupplierStep::Preset if self.original.is_some() => return true,
            SupplierStep::Preset => SupplierStep::Name,
            SupplierStep::BaseUrl => SupplierStep::Preset,
            SupplierStep::Auth => SupplierStep::BaseUrl,
            SupplierStep::Credential => {
                self.key.zeroize();
                SupplierStep::Auth
            }
            SupplierStep::Review if matches!(self.auth, Auth::File | Auth::Managed) => {
                SupplierStep::Credential
            }
            SupplierStep::Review => SupplierStep::Auth,
        };
        false
    }

    pub fn paste(&mut self, text: &str) {
        match self.step {
            SupplierStep::Name => {
                let _ = self.id.insert(text, 48);
            }
            SupplierStep::BaseUrl => {
                let _ = self.base.insert(text, 4096);
            }
            SupplierStep::Credential if self.auth == Auth::File => {
                let _ = self.key_file.insert(text, 4096);
            }
            SupplierStep::Credential
                if self.auth == Auth::Managed && self.key.len() + text.len() <= 8192 =>
            {
                self.key.push_str(text)
            }
            _ => (),
        }
    }

    pub fn key(
        &mut self,
        key: KeyEvent,
        revision: &str,
        language: Language,
    ) -> Result<Option<Request>, String> {
        if key.code == KeyCode::Enter && key.kind == KeyEventKind::Press {
            self.step = match self.step {
                SupplierStep::Name => {
                    if !identifier(self.id.text()) {
                        return Err(language
                            .text(
                                "Use 1–48 letters, digits, hyphens or underscores.",
                                "使用 1–48 个字母、数字、连字符或下划线。",
                            )
                            .into());
                    }
                    SupplierStep::Preset
                }
                SupplierStep::Preset => SupplierStep::BaseUrl,
                SupplierStep::BaseUrl => {
                    provider_api_root(self.root().ok_or("Enter a Base URL.")?)?;
                    let auths = self.auths();
                    if !auths.contains(&self.auth) {
                        self.auth = auths[0];
                    }
                    SupplierStep::Auth
                }
                SupplierStep::Auth if matches!(self.auth, Auth::Managed | Auth::File) => {
                    SupplierStep::Credential
                }
                SupplierStep::Auth => SupplierStep::Review,
                SupplierStep::Credential => {
                    if self.auth == Auth::Managed {
                        validate_api_key(&self.key)?;
                    }
                    if self.auth == Auth::File && self.key_file.text().trim().is_empty() {
                        return Err(language
                            .text(
                                "Enter the API key file path.",
                                "请输入 API 密钥文件的路径。",
                            )
                            .into());
                    }
                    SupplierStep::Review
                }
                SupplierStep::Review => {
                    let supplier = self.id.text().to_owned();
                    let target = if self.original.is_some() {
                        ModelSupplierTarget::Existing { supplier }
                    } else {
                        ModelSupplierTarget::New { supplier }
                    };
                    let endpoint = self.base.text().trim();
                    let credential = match self.auth {
                        Auth::Keep => ModelProfileCredentialInput::Keep,
                        Auth::Managed => ModelProfileCredentialInput::Managed {
                            key: self.key.to_string(),
                        },
                        Auth::File => ModelProfileCredentialInput::File {
                            path: self.key_file.text().trim().into(),
                        },
                        Auth::None => ModelProfileCredentialInput::None,
                    };
                    return Ok(Some(Request::SaveSupplier(ModelSupplierSaveParams {
                        target,
                        revision: revision.into(),
                        preset: PRESETS[self.preset].0,
                        base_url: (!endpoint.is_empty()).then(|| endpoint.into()),
                        credential,
                    })));
                }
            };
            return Ok(None);
        }
        match self.step {
            SupplierStep::Name => text_input(&mut self.id, key, 48),
            SupplierStep::Preset => step(key.code, &mut self.preset, PRESETS.len()),
            SupplierStep::BaseUrl => text_input(&mut self.base, key, 4096),
            SupplierStep::Auth => {
                let options = self.auths();
                let mut index = options
                    .iter()
                    .position(|item| *item == self.auth)
                    .unwrap_or(0);
                step(key.code, &mut index, options.len());
                if self.auth != options[index] {
                    self.key.zeroize();
                    self.auth = options[index];
                }
            }
            SupplierStep::Credential if self.auth == Auth::File => {
                text_input(&mut self.key_file, key, 4096)
            }
            SupplierStep::Review => self.review.key(key.code),
            SupplierStep::Credential if self.auth == Auth::Managed => match key.code {
                KeyCode::Backspace => {
                    self.key.pop();
                }
                KeyCode::Char(ch)
                    if !ch.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && self.key.len() + ch.len_utf8() <= 8192 =>
                {
                    self.key.push(ch)
                }
                _ => (),
            },
            _ => (),
        }
        Ok(None)
    }

    pub fn draw(&self, frame: &mut Frame<'_>, area: Rect, palette: &Palette, language: Language) {
        match self.step {
            SupplierStep::Name => input(
                frame,
                area,
                palette,
                language.text("Supplier ID", "供应商标识"),
                &self.id,
                language.text("e.g. office", "例如 office"),
            ),
            SupplierStep::Preset => choices(
                frame,
                area,
                palette,
                language.text("Endpoint preset", "连接地址预设"),
                PRESETS.iter().map(|(_, label)| (*label).into()).collect(),
                self.preset,
            ),
            SupplierStep::BaseUrl => input(
                frame,
                area,
                palette,
                "Base URL",
                &self.base,
                preset_root(self.preset).unwrap_or("https://example.com/v1"),
            ),
            SupplierStep::Auth => {
                let auths = self.auths();
                choices(
                    frame,
                    area,
                    palette,
                    language.text("Credentials", "凭据"),
                    auths.iter().map(|a| a.label(language).into()).collect(),
                    auths.iter().position(|a| *a == self.auth).unwrap_or(0),
                );
            }
            SupplierStep::Credential if self.auth == Auth::Managed => {
                let mask = "•".repeat(self.key.chars().count().min(area.width as usize));
                input(
                    frame,
                    area,
                    palette,
                    language.text("API key · hidden", "API 密钥（已隐藏）"),
                    &editor(&mask, 4096),
                    language.text("Paste or type your key", "粘贴或输入密钥"),
                );
            }
            SupplierStep::Credential => input(
                frame,
                area,
                palette,
                language.text("API key file", "API 密钥文件"),
                &self.key_file,
                language.text("Path relative to config.toml", "相对于 config.toml 的路径"),
            ),
            SupplierStep::Review => self.review.draw(
                frame,
                area,
                palette,
                &[
                    (language.text("Supplier", "供应商"), self.id.text()),
                    ("Base URL", self.root().unwrap_or_default()),
                    (
                        language.text("Credentials", "凭据"),
                        self.auth.label(language),
                    ),
                ],
            ),
        }
    }
}

#[derive(Default)]
struct ReviewScroll {
    offset: Cell<u16>,
}

impl ReviewScroll {
    fn reset(&self) {
        self.offset.set(0);
    }

    fn key(&self, key: KeyCode) {
        self.offset.set(match key {
            KeyCode::Home => 0,
            KeyCode::End => u16::MAX,
            _ => self.offset.get().saturating_add_signed(scroll_delta(key)),
        });
    }

    fn draw(&self, frame: &mut Frame<'_>, area: Rect, palette: &Palette, values: &[(&str, &str)]) {
        let [title, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(area);
        frame.render_widget(Line::styled("Review and save", palette.label), title);
        let lines = values
            .iter()
            .map(|(label, value)| {
                Line::from(vec![
                    Span::styled(format!("{label}: "), palette.quiet),
                    Span::raw(clean(value)),
                ])
            })
            .collect::<Vec<_>>();
        let details = Paragraph::new(lines).wrap(Wrap { trim: true });
        let extent = details
            .line_count(body.width.max(1))
            .saturating_sub(usize::from(body.height));
        let offset = self.offset.get().min(extent.min(u16::MAX as usize) as u16);
        self.offset.set(offset);
        frame.render_widget(details.scroll((offset, 0)), body);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BindingStep {
    Name,
    Supplier,
    Protocol,
    Model,
    Catalog,
    Effort,
    Review,
}

pub(super) struct Binding {
    original: Option<ModelSupplierProfile>,
    step: BindingStep,
    id: Editor,
    model: Editor,
    catalog: super::super::setup_catalog::Catalog,
    discovered: Option<fliuno_protocol::ProviderModel>,
    importing: bool,
    catalog_route: Option<usize>,
    search: Editor,
    browse: bool,
    supplier: usize,
    route: usize,
    effort: usize,
    review: ReviewScroll,
}

impl Binding {
    pub fn new(
        original: Option<&ModelSupplierProfile>,
        snapshot: &ModelSupplierSnapshot,
        browse: bool,
    ) -> Self {
        let supplier = original
            .and_then(|entry| entry.supplier.as_deref())
            .and_then(|id| snapshot.suppliers.iter().position(|entry| entry.id == id))
            .unwrap_or(0);
        let route = original
            .and_then(|entry| entry.protocol.as_deref())
            .and_then(|protocol| {
                MODEL_ROUTES
                    .iter()
                    .position(|route| route.protocol.as_str() == protocol)
            })
            .unwrap_or_else(|| Self::default_route(&snapshot.suppliers[supplier]));
        let effort = original
            .and_then(|entry| entry.reasoning_effort.as_deref())
            .and_then(|effort| {
                MODEL_ROUTES[route]
                    .provider
                    .reasoning_efforts()
                    .iter()
                    .position(|option| option.as_str() == effort)
            })
            .map_or(0, |index| index + 1);
        Self {
            original: original.cloned(),
            step: if original.is_some() {
                BindingStep::Supplier
            } else {
                BindingStep::Name
            },
            id: Editor::default(),
            model: editor(
                original
                    .and_then(|entry| entry.model.as_deref())
                    .unwrap_or_default(),
                256,
            ),
            catalog: Default::default(),
            discovered: None,
            importing: false,
            catalog_route: None,
            search: Editor::default(),
            browse,
            supplier,
            route,
            effort,
            review: ReviewScroll::default(),
        }
    }

    pub fn import(snapshot: &ModelSupplierSnapshot, supplier: usize) -> (Self, Request) {
        let mut draft = Self::new(None, snapshot, true);
        draft.supplier = supplier;
        draft.route = Self::default_route(&snapshot.suppliers[supplier]);
        draft.importing = true;
        draft.step = BindingStep::Catalog;
        let request = draft.query(snapshot, None);
        (draft, request)
    }

    fn default_route(supplier: &ModelSupplierEntry) -> usize {
        use fliuno_config::ModelProtocol;
        let protocol = if supplier.credential == ModelProfileCredentialStatus::Keyless {
            ModelProtocol::ChatCompletions
        } else {
            match supplier.preset {
                Some(ModelSupplierPreset::Anthropic) => ModelProtocol::Messages,
                Some(ModelSupplierPreset::Gemini) => ModelProtocol::Interactions,
                Some(ModelSupplierPreset::OpenAi) => ModelProtocol::Responses,
                _ => ModelProtocol::ChatCompletions,
            }
        };
        MODEL_ROUTES
            .iter()
            .position(|route| route.protocol == protocol)
            .expect("supported binding route")
    }

    fn routes(supplier: &ModelSupplierEntry) -> impl Iterator<Item = usize> + use<> {
        let keyless = supplier.credential == ModelProfileCredentialStatus::Keyless;
        (0..MODEL_ROUTES.len()).filter(move |index| {
            !keyless
                || MODEL_ROUTES[*index].protocol == fliuno_config::ModelProtocol::ChatCompletions
        })
    }

    fn efforts(&self) -> impl Iterator<Item = (&'static str, Option<&'static str>)> {
        std::iter::once(("Adapter default", None)).chain(
            MODEL_ROUTES[self.route]
                .provider
                .reasoning_efforts()
                .iter()
                .filter(|value| {
                    self.discovered
                        .as_ref()
                        .filter(|model| model.id == self.model.text().trim())
                        .is_none_or(|model| {
                            model
                                .reasoning_efforts
                                .as_ref()
                                .map_or(model.supports_thinking != Some(false), |efforts| {
                                    efforts.iter().any(|effort| effort == value.as_str())
                                })
                        })
                })
                .map(|value| (value.as_str(), Some(value.as_str()))),
        )
    }

    pub fn reviewing(&self) -> bool {
        self.step == BindingStep::Review
    }

    pub fn in_catalog(&self) -> bool {
        self.step == BindingStep::Catalog
    }

    pub fn install_catalog(&mut self, preview: ModelCatalogPreview) {
        if self.in_catalog() {
            self.catalog.install_preview(preview);
        }
    }

    pub fn catalog_hints(&self, language: Language) -> Option<[&'static str; 2]> {
        match self.step {
            BindingStep::Model if self.browse => Some([
                language.text(
                    "Enter Next  ·  F4 Browse models  ·  Esc Back",
                    "Enter 下一步  ·  F4 浏览模型  ·  Esc 返回",
                ),
                language.text("F5 Discard draft and reload", "F5 放弃草稿并重载"),
            ]),
            BindingStep::Catalog => Some([
                if self.catalog.selected(self.search.text()).is_some() {
                    language.text(
                        "Enter Pick  ·  Esc Back  ·  F2 Protocol",
                        "Enter 选这个模型  ·  Esc 返回  ·  F2 换协议",
                    )
                } else {
                    language.text("Esc Back  ·  F2 Protocol", "Esc 返回  ·  F2 换协议")
                },
                if self.catalog.cursor().is_some() {
                    language.text(
                        "↑↓ Select  ·  F6 More  ·  F5 Refresh",
                        "↑↓ 选择  ·  F6 更多  ·  F5 刷新",
                    )
                } else {
                    language.text("↑↓ Select  ·  F5 Refresh", "↑↓ 选择  ·  F5 刷新")
                },
            ]),
            _ => None,
        }
    }

    pub fn catalog_height(&self) -> Option<u16> {
        self.in_catalog().then(|| {
            // Space for the border, filter, status, and up to seven catalog rows.
            (8 + self.catalog.visible_rows(self.search.text())).max(10)
        })
    }

    fn query(&mut self, snapshot: &ModelSupplierSnapshot, cursor: Option<String>) -> Request {
        self.catalog.page_requested(cursor.clone());
        Request::BrowseSupplier(ModelSupplierCatalogParams {
            supplier: snapshot.suppliers[self.supplier].id.clone(),
            revision: snapshot.revision.clone(),
            protocol: MODEL_ROUTES[self.route].protocol.as_str().into(),
            cursor,
        })
    }

    fn catalog_key(
        &mut self,
        event: KeyEvent,
        snapshot: &ModelSupplierSnapshot,
        busy: bool,
    ) -> Option<Request> {
        if !busy && event.kind == KeyEventKind::Press {
            match event.code {
                KeyCode::Enter => {
                    if let Some(model) = self.catalog.selected_entry(self.search.text()).cloned() {
                        self.model = editor(&model.id, 256);
                        self.effort = 0;
                        if self.importing {
                            let suggested = profile_id_for_model(&model.id, snapshot);
                            self.id = editor(&suggested, 48);
                            self.step = BindingStep::Name;
                        } else {
                            self.step = BindingStep::Model;
                        }
                        self.discovered = Some(model);
                    }
                    return None;
                }
                KeyCode::F(2) => {
                    self.catalog_route = Some(self.route);
                    self.step = BindingStep::Protocol;
                    return None;
                }
                KeyCode::F(5) => return Some(self.query(snapshot, None)),
                KeyCode::F(6) => {
                    let cursor = self.catalog.cursor()?.to_owned();
                    return Some(self.query(snapshot, Some(cursor)));
                }
                _ => (),
            }
        }
        if matches!(event.code, KeyCode::Up | KeyCode::Down) {
            self.catalog.navigate(event.code, self.search.text());
        } else {
            let before = self.search.text().to_owned();
            text_input(&mut self.search, event, 256);
            if before != self.search.text() {
                self.catalog.reset_selection();
            }
        }
        None
    }

    pub fn back(&mut self) -> bool {
        self.review.reset();
        if let Some(route) = self.catalog_route.take() {
            self.route = route;
            self.step = BindingStep::Catalog;
            return false;
        }
        self.step = match self.step {
            BindingStep::Name if self.importing => BindingStep::Catalog,
            BindingStep::Name => return true,
            BindingStep::Supplier if self.original.is_some() => return true,
            BindingStep::Supplier => BindingStep::Name,
            BindingStep::Protocol => BindingStep::Supplier,
            BindingStep::Model => BindingStep::Protocol,
            BindingStep::Catalog if self.importing => return true,
            BindingStep::Catalog => BindingStep::Model,
            BindingStep::Effort if self.importing => BindingStep::Name,
            BindingStep::Effort => BindingStep::Model,
            BindingStep::Review => BindingStep::Effort,
        };
        false
    }

    pub fn paste(&mut self, text: &str) {
        match self.step {
            BindingStep::Name => {
                let _ = self.id.insert(text, 48);
            }
            BindingStep::Model => {
                let _ = self.model.insert(text, 256);
            }
            BindingStep::Catalog if self.search.insert(text, 256) => {
                self.catalog.reset_selection();
            }
            _ => (),
        }
    }

    pub fn key(
        &mut self,
        event: KeyEvent,
        snapshot: &ModelSupplierSnapshot,
        busy: bool,
        language: Language,
    ) -> Result<Option<Request>, String> {
        if self.in_catalog() {
            return Ok(self.catalog_key(event, snapshot, busy));
        }
        if self.browse
            && self.step == BindingStep::Model
            && event.code == KeyCode::F(4)
            && event.kind == KeyEventKind::Press
        {
            self.step = BindingStep::Catalog;
            self.search = Editor::default();
            return Ok(Some(self.query(snapshot, None)));
        }
        let supplier = &snapshot.suppliers[self.supplier];
        if event.code == KeyCode::Enter && event.kind == KeyEventKind::Press {
            self.step = match self.step {
                BindingStep::Name => {
                    if !identifier(self.id.text()) {
                        return Err(language
                            .text(
                                "Use 1–48 letters, digits, hyphens or underscores.",
                                "使用 1–48 个字母、数字、连字符或下划线。",
                            )
                            .into());
                    }
                    if snapshot
                        .models
                        .iter()
                        .any(|entry| entry.profile.as_deref() == Some(self.id.text()))
                    {
                        return Err(language
                            .text(
                                "A model profile already uses this name.",
                                "已有模型档案使用这个标识。",
                            )
                            .into());
                    }
                    if self.importing {
                        BindingStep::Effort
                    } else {
                        BindingStep::Supplier
                    }
                }
                BindingStep::Supplier => {
                    if supplier.credential == ModelProfileCredentialStatus::Unconfigured {
                        return Err(language
                            .text(
                                "Configure the supplier's credential first.",
                                "请先设置供应商凭据。",
                            )
                            .into());
                    }
                    if !Self::routes(supplier).any(|index| index == self.route) {
                        self.route = Self::default_route(supplier);
                        self.effort = 0;
                    }
                    BindingStep::Protocol
                }
                BindingStep::Protocol if self.catalog_route.is_some() => {
                    if self.catalog_route.take() != Some(self.route) {
                        self.discovered = None;
                        self.effort = 0;
                    }
                    self.step = BindingStep::Catalog;
                    return Ok(Some(self.query(snapshot, None)));
                }
                BindingStep::Protocol => BindingStep::Model,
                BindingStep::Model => {
                    if self.model.text().trim().is_empty() {
                        return Err(language
                            .text(
                                "Enter the model ID accepted by this endpoint.",
                                "请输入该服务接受的模型 ID。",
                            )
                            .into());
                    }
                    BindingStep::Effort
                }
                BindingStep::Catalog => return Ok(None),
                BindingStep::Effort => BindingStep::Review,
                BindingStep::Review => {
                    let target = match &self.original {
                        None => ModelProfileConnectionTarget::New {
                            profile: self.id.text().into(),
                        },
                        Some(entry) => match &entry.profile {
                            Some(profile) => ModelProfileConnectionTarget::Existing {
                                profile: profile.clone(),
                            },
                            None => ModelProfileConnectionTarget::Base,
                        },
                    };
                    return Ok(Some(Request::BindSupplier(ModelSupplierBindingParams {
                        target,
                        revision: snapshot.revision.clone(),
                        supplier: supplier.id.clone(),
                        protocol: MODEL_ROUTES[self.route].protocol.as_str().into(),
                        model: self.model.text().trim().into(),
                        reasoning_effort: self
                            .efforts()
                            .nth(self.effort)
                            .and_then(|(_, value)| value)
                            .map(str::to_owned),
                    })));
                }
            };
            return Ok(None);
        }
        match self.step {
            BindingStep::Name => text_input(&mut self.id, event, 48),
            BindingStep::Supplier => {
                let old = self.supplier;
                step(event.code, &mut self.supplier, snapshot.suppliers.len());
                if old != self.supplier {
                    self.route = Self::default_route(&snapshot.suppliers[self.supplier]);
                    self.discovered = None;
                    self.effort = 0;
                }
            }
            BindingStep::Protocol => {
                let routes = Self::routes(supplier).collect::<Vec<_>>();
                let mut index = routes.iter().position(|&i| i == self.route).unwrap_or(0);
                step(event.code, &mut index, routes.len());
                if self.route != routes[index] {
                    self.route = routes[index];
                    if self.catalog_route.is_none() {
                        self.discovered = None;
                        self.effort = 0;
                    }
                }
            }
            BindingStep::Model => text_input(&mut self.model, event, 256),
            BindingStep::Catalog => (),
            BindingStep::Effort => {
                let count = self.efforts().count();
                step(event.code, &mut self.effort, count);
            }
            BindingStep::Review => self.review.key(event.code),
        }
        Ok(None)
    }

    pub fn draw(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        palette: &Palette,
        snapshot: &ModelSupplierSnapshot,
        language: Language,
    ) {
        let supplier = &snapshot.suppliers[self.supplier];
        match self.step {
            BindingStep::Name => input(
                frame,
                area,
                palette,
                language.text("Model profile ID", "模型档案标识"),
                &self.id,
                language.text("e.g. daily", "例如 daily"),
            ),
            BindingStep::Supplier => choices(
                frame,
                area,
                palette,
                language.text("Supplier connection", "供应商连接"),
                snapshot
                    .suppliers
                    .iter()
                    .map(|entry| supplier_label(entry, language))
                    .collect(),
                self.supplier,
            ),
            BindingStep::Protocol => {
                let routes = Self::routes(supplier).collect::<Vec<_>>();
                choices(
                    frame,
                    area,
                    palette,
                    language.text("Conversation protocol", "对话协议"),
                    routes
                        .iter()
                        .map(|&i| MODEL_ROUTES[i].protocol.as_str().into())
                        .collect(),
                    routes.iter().position(|&i| i == self.route).unwrap_or(0),
                );
            }
            BindingStep::Model => input(
                frame,
                area,
                palette,
                language.text("Model ID", "模型 ID"),
                &self.model,
                language.text("ID accepted by the endpoint", "填写服务接受的模型 ID"),
            ),
            BindingStep::Catalog => {
                let status = Paragraph::new(Line::styled(
                    self.catalog.localized_status(self.search.text(), language),
                    palette.quiet,
                ))
                .wrap(Wrap { trim: true });
                let status_height = status.line_count(area.width.max(1)).min(2) as u16;
                let [heading, field, status_area, list] = Layout::vertical([
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Length(status_height),
                    Constraint::Min(0),
                ])
                .areas(area);
                frame.render_widget(
                    Line::from(vec![
                        Span::styled(language.text("Supplier: ", "供应商："), palette.quiet),
                        Span::raw(format!(
                            "{} · {}",
                            supplier.id,
                            MODEL_ROUTES[self.route].protocol.as_str()
                        )),
                    ]),
                    heading,
                );
                draw_field(
                    frame,
                    field,
                    &self.search,
                    language.text("Filter by ID or name", "按 ID 或名称筛选"),
                    palette,
                );
                frame.render_widget(status, status_area);
                self.catalog
                    .draw(frame, list, self.search.text(), palette.choice);
            }
            BindingStep::Effort => choices(
                frame,
                area,
                palette,
                if self.discovered.as_ref().is_some_and(|model| {
                    model.id == self.model.text().trim()
                        && (model.reasoning_efforts.is_some()
                            || model.supports_thinking == Some(false))
                }) {
                    language.text(
                        "Reasoning · Reported by the service",
                        "思考强度 · 服务已声明",
                    )
                } else {
                    language.text(
                        "Reasoning · Choose if your model supports it",
                        "思考强度 · 请按模型实际支持的档位选择",
                    )
                },
                self.efforts()
                    .map(|(label, value)| {
                        if value.is_none() {
                            language.text("Adapter default", "使用协议默认值").into()
                        } else {
                            label.into()
                        }
                    })
                    .collect(),
                self.effort,
            ),
            BindingStep::Review => self.review.draw(
                frame,
                area,
                palette,
                &[
                    (
                        language.text("Profile", "档案"),
                        self.original.as_ref().map_or(self.id.text(), |entry| {
                            entry.profile.as_deref().unwrap_or("[model]")
                        }),
                    ),
                    (language.text("Supplier", "供应商"), &supplier.id),
                    ("Base URL", &supplier.base_url),
                    (
                        language.text("Protocol", "协议"),
                        MODEL_ROUTES[self.route].protocol.as_str(),
                    ),
                    (language.text("Model", "模型"), self.model.text().trim()),
                    (
                        language.text("Reasoning", "思考强度"),
                        self.efforts()
                            .nth(self.effort)
                            .and_then(|(_, value)| value)
                            .unwrap_or(language.text("Adapter default", "使用协议默认值")),
                    ),
                ],
            ),
        }
    }
}

fn profile_id_for_model(model: &str, snapshot: &ModelSupplierSnapshot) -> String {
    let mut base: String = model
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    base = base.trim_matches('-').to_owned();
    if base.is_empty() {
        base.push_str("model");
    }
    let exists = |id: &str| {
        snapshot
            .models
            .iter()
            .any(|entry| entry.profile.as_deref() == Some(id))
    };
    if !exists(&base) {
        return base;
    }
    (2..=snapshot.models.len() + 1)
        .find_map(|suffix| {
            let id = format!("{base}-{suffix}");
            (!exists(&id)).then_some(id)
        })
        .unwrap_or(base)
}
