import type { UsageQuery, UsageSummary, UsagePage } from "./usage";
import type {
  ApiKeyQuery,
  ApiKeyPage,
  ApiKeyView,
  ApiKeyMutation,
  KeyMutationResult,
  KeyReference,
  KeyScope,
  RevealedApiKey,
} from "./api-keys";
/** Ordinary IPC DTOs omit secrets. API Key reveal is a separate, explicit ephemeral reply. */
export type ClientKind = "codex" | "claude";
export type ClaudeModelMapping = {
  sonnet: string;
  opus: string;
  haiku: string;
};
export type Theme = "system" | "light" | "dark";
export type Locale = "zh-CN" | "en";
export const CAPABILITIES = {
  responses: "openai.responses",
  messages: "anthropic.messages",
  imageGeneration: "openai.images.generations",
  imageEdit: "openai.images.edits",
} as const;
export type PublicError = {
  unsupported_parameters?: string[];
  code: string;
  message: string;
  retryable: boolean;
};
export type Money = {
  amount: string | null;
  currency: string | null;
  status: "known" | "unknown" | "pending" | "conflict" | "unlimited";
};
export type ResultState =
  "historical" | "confirmed" | "incomplete" | "conflict" | "unconfirmed";
export type ChargeState =
  | "incomplete"
  | "reconciliation_pending"
  | "charged"
  | "recorded"
  | "pending"
  | "unbilled"
  | "unavailable";
export type Charge = {
  amount: string | null;
  currency: string | null;
  request_id: string | null;
};
export type PricingMeter =
  | "input"
  | "cached_input"
  | "cache_write"
  | "cache_write_5m"
  | "cache_write_1h"
  | "cache_write_30m"
  | "cache_write_12h"
  | "output"
  | "reasoning"
  | "request"
  | "image"
  | "text_input"
  | "cached_text_input"
  | "image_input"
  | "cached_image_input"
  | "image_output";
export type PriceView = {
  currency: string | null;
  source:
    | "sales"
    | "official"
    | "configured_reference"
    | "operator_estimate"
    | "unknown";
  status:
    | "configured"
    | "partial"
    | "unpriced_free"
    | "unconfigured"
    | "unavailable"
    | "unknown";
  rates: {
    meter: PricingMeter;
    unit_size: number;
    unit_price: string | null;
  }[];
};
export type ImagePricingScenario = "standard" | "advanced";
export type ImageBillingMode = "image_count" | "image_tokens_v1";
export type ImagePricingProfile = {
  scenario: ImagePricingScenario;
  configured: boolean;
  image_billing_mode: ImageBillingMode | null;
  pricing: PriceView | null;
};
export type ImageParameterConstraints = {
  max_results: number;
  max_inputs: number;
  maximum_request_bytes: number;
  prompt_maximum_bytes: number;
  qualities: ("auto" | "low" | "medium" | "high" | "xhigh" | "max")[];
  sizes: string[];
  backgrounds: ("auto" | "opaque" | "transparent")[];
  verified: boolean;
  contract?: string | null;
  output_formats?: ("png" | "jpeg" | "webp")[];
  output_compression?: boolean;
  complexities?: ("low" | "medium" | "high")[];
  custom_size?: ImageSizeConstraints | null;
  request_timeout_seconds?: number | null;
};
export type ImageSizeConstraints = {
  multiple: number;
  min_edge: number;
  max_edge: number;
  min_pixels: number;
  max_pixels: number;
  max_aspect_ratio: number;
};
export type PricingFreshnessView = {
  captured_at: string | null;
  refresh_after_ms: number;
  expires_at: string;
};
export type AccountView = {
  id: string;
  label: string;
  email: string | null;
  updated_at: string | null;
  member: boolean;
  wallet: Money | null;
  session_packages?: SessionPackageStatusView[];
  session_package_freshness?: PricingFreshnessView | null;
  session_package_scope?: string | null;
  budget: {
    available: Money;
    limit: Money | null;
    monthly_spent?: string | null;
    mode: string;
    period: string | null;
  } | null;
};
export type SessionPackageStatusView = {
  contract?:
    | "session-packages-v1"
    | "session-packages-v2"
    | "session-packages-v3"
    | "session-packages-postpaid-status-v1"
    | "image-count-packages-v1"
    | null;
  api_key_id: string;
  binding_revision: number;
  order_id: string | null;
  name: string | null;
  state: string;
  kind:
    | "tokens"
    | "amount"
    | "rate"
    | "periodic_tokens"
    | "images"
    | "exclusive_account"
    | null;
  budget_basis?: "image_count_only_v1" | null;
  starts_at: string | null;
  ends_at: string | null;
  remaining_tokens: number | null;
  remaining_amount: Money | null;
  reserved_tokens: number | null;
  reserved_amount: Money | null;
  concurrency: number | null;
  rpm: number | null;
  available_concurrency?: number | null;
  remaining_rpm?: number | null;
  reserved_generations?: number | null;
  reason?: string | null;
  next_step?: string | null;
  retry_at?: string | null;
  payg_fallback?: boolean | null;
  models?: Array<{
    id: string;
    slug: string;
    display_name: string;
    image_stream_identity_contract?: "indexed-finals-v1" | null;
  }>;
  period?: PackagePeriodView | null;
  window?: PackageWindowView | null;
  images?: {
    standard: PackageImageQuotaView | null;
    advanced: PackageImageQuotaView | null;
  } | null;
  review?: { generations: number; tokens: number; images: number } | null;
  chain?: {
    id: string;
    current_order_id: string;
    pending: Array<{ order_id: string; starts_at: string; ends_at: string }>;
  } | null;
  exclusive?: ExclusiveAccountView | null;
  g02_postpaid?: G02PostpaidView | null;
};
export type G02PostpaidView = {
  contract: "session-packages-postpaid-v1";
  features: ["automatic_compaction", "hosted_tools"];
  max_concurrent_tasks: 1;
};
export type ExclusiveAccountView = {
  contract: "exclusive-account-v1";
  order_revision: number;
  assignment_revision: number | null;
  assignment_delivered?: boolean | null;
  state: string;
  delivered_at: string | null;
  starts_at: string | null;
  ends_at: string | null;
  remaining_seconds: number | null;
  upstream_usage: {
    status: "current" | "stale" | "unavailable" | "historical" | "failed";
    read_at: string | null;
    updated_at: string | null;
    windows: Array<{
      id: string;
      label: string;
      used_percent: number | null;
      resets_at: string | null;
      window_seconds: number | null;
    }>;
  };
  order_usage: {
    requests: number;
    tokens: number | null;
    input_tokens: number | null;
    output_tokens: number | null;
    unknown_requests: number;
  };
  segments: Array<{
    assignment_revision: number;
    starts_at: string;
    ends_at: string | null;
    requests: number;
    tokens: number | null;
  }>;
};
export type PackagePeriodView = {
  id: string;
  index: number;
  starts_at: string;
  ends_at: string;
  limit: number | null;
  consumed: number;
  reserved: number;
  remaining: number | null;
};
export type PackageWindowView = Omit<
  PackagePeriodView,
  "limit" | "remaining"
> & {
  limit: number;
  remaining: number;
  next_recovery_at: string | null;
};
export type PackageImageQuotaView = {
  limit: number;
  consumed: number;
  reserved: number;
  remaining: number;
};
export type SessionView = {
  status:
    | "logged_out"
    | "authorizing"
    | "authenticated"
    | "refreshing"
    | "expired"
    | "revoked"
    | "vault_unavailable";
  panel_origin: string | null;
  account: AccountView | null;
  inference_credential_status:
    "unavailable" | "ready" | "permission_denied" | "revoked";
};
export type ConnectionView = {
  id: string;
  label: string;
  panel_origin: string;
  account_id: string;
  node_id: string | null;
  node_label: string | null;
  edge_base_url: string | null;
  /** Legacy native credential namespace; never a model authorization scope. */
  provider_id: string;
  revision: number;
  credential_revision: string | null;
  api_key_id?: string | null;
  permission_state: "allowed" | "readonly" | "unavailable";
};
export type NodeView = {
  id: string;
  label: string;
  base_url: string;
  available: boolean;
  maximum_request_bytes: number;
  capabilities: string[];
  revision: string;
};
export type NodeLatencyView = {
  node_id: string;
  node_revision: string;
  status: "available" | "timeout" | "failed";
  milliseconds: number | null;
  measured_at: string;
};
export type ClientView = {
  client: ClientKind;
  installed: boolean;
  display_name: string;
  version: string | null;
  bundle_id: string | null;
  app_path: string | null;
  config_paths: string[];
  platform_supported: boolean;
  managed: "yes" | "no" | "unknown";
  configuration_access: "allowed" | "blocked" | "unverified";
  configuration_access_revision: string | null;
  configuration_state: "not_configured" | "saved" | "conflict" | "unsupported";
  loaded_state: "unconfirmed" | "restart_required" | "confirmed";
  connection_state: "not_tested" | "passed" | "failed";
  activation_state?:
    | "waiting_restart"
    | "waiting_start"
    | "connected"
    | "unverified"
    | "unavailable"
    | null;
  configuration_revision: string | null;
  codex_route_revision?: string | null;
  claude_route_revision?: string | null;
  loaded_evidence: ClientEvidence | null;
  connection_evidence: ClientEvidence | null;
  manual_steps: string[];
  catalog_sync?: {
    state: "updated" | "current" | "blocked";
    checked_at: string;
    model_count: number;
    error: string | null;
  } | null;
};
export type ClientEvidence = {
  kind:
    | "client_runtime_observation"
    | "fake_gateway_request"
    | "authorized_gateway_record";
  observed_at: string;
  configuration_revision: string;
  client_version: string;
  account_id: string;
  connection_id: string;
  connection_revision: number;
  node_id: string;
  model_id: string;
};
export type CodexCatalogBinding =
  | { state: "unavailable"; verified: false }
  | {
      state: "declared";
      verified: false;
      profile_id: string;
      cli_version: string;
      source_sha256: string;
      template_slug: string;
    };
export type ModelReasoning = {
  state: "unrestricted" | "restricted";
  capability_status: "supported" | "unknown" | "not_applicable";
  supported_efforts: string[];
  allowed_efforts: string[] | null;
  default_effort: string | null;
  revision: number | null;
};
export type ModelCapabilities = {
  contract: "orivelle.model-capabilities.v1";
  status: "known" | "unknown";
  upstream_model?: string;
  fixed_efforts: string[] | null;
  reasoning_modes: ("fixed" | "pro" | "persistent")[] | null;
  service_tiers: string[] | null;
  context: {
    api: {
      window: number | null;
      max_input: number | null;
      max_output: number | null;
    } | null;
    codex: {
      window: number | null;
      max_window: number | null;
      effective_percent: number | null;
    } | null;
  } | null;
  input_modalities: ("text" | "image" | "audio")[] | null;
  tools: {
    function_calling: boolean | null;
    structured_outputs: boolean | null;
    configuration_update: boolean | null;
    steering: boolean | null;
    clock: boolean | null;
    video_read: boolean | null;
  } | null;
  channels: {
    openai_api: {
      persistent?: string | null;
      native_media?: string | null;
    } | null;
    codex_oauth: {
      persistent?: string | null;
      native_media?: string | null;
    } | null;
  } | null;
  codex_client?: {
    shell_type: string | null;
    use_responses_lite: boolean | null;
    supports_reasoning_effort_updates: boolean | null;
  } | null;
};
export type ModelView = {
  id: string;
  label: string;
  provider_id: string;
  revision: string;
  category: "text" | "image";
  capabilities: string[];
  execution_profile: string | null;
  image_billing_mode: "image_count" | "image_tokens_v1" | null;
  image_pricing?: ImagePricingProfile[] | null;
  reasoning_efforts: string[];
  reasoning: ModelReasoning | null;
  model_capabilities?: ModelCapabilities | null;
  codex_catalog_binding: CodexCatalogBinding | null;
  support_status: "verified" | "unverified" | "unsupported";
  image_parameters: ImageParameterConstraints | null;
  image_api_parameters?: ImageApiParameters | null;
  sales_price: PriceView | null;
  pricing_freshness?: {
    captured_at: string | null;
    refresh_after_ms: number;
    expires_at: string;
  } | null;
  official_price: PriceView | null;
};
export type ImageApiParameters = {
  contract: "openai-images-api-v1";
  parameters: ImageParameterConstraints;
  prompt_maximum_characters: number;
  mask: boolean;
  markup: boolean;
  stream: boolean;
  partial_images_maximum: number;
  input_fidelities: string[];
  moderations: string[];
  svg_reasoning_efforts: string[];
  gif_frame_count: { min: number; max: number; default: number };
  gif_frame_duration_ms: { min: number; max: number; default: number };
};
export type ImageInput = {
  id: string;
  name: string;
  mime: "image/png" | "image/jpeg" | "image/webp";
  bytes: number;
  width: number;
  height: number;
  preview_url: string | null;
};
export type ImageParameters = {
  n?: number;
  quality?: "auto" | "low" | "medium" | "high" | "xhigh" | "max";
  size?: string;
  background?: "auto" | "opaque" | "transparent";
  output_format?: "png" | "jpeg" | "webp" | "svg" | "gif";
  output_compression?: number;
  complexity?: "low" | "medium" | "high";
  stream?: boolean;
  partial_images?: number;
  moderation?: "auto" | "low";
  input_fidelity?: "low" | "high";
  frame_count?: number;
  frame_duration_ms?: number;
  svg?: { model: string; reasoning?: { effort?: string } };
};
export type ImageResultParameters = {
  quality: string | null;
  size: string | null;
  background: string | null;
  output_format: string | null;
  observed_model: string | null;
};
export type ImageInputsEvent = {
  account_id: string;
  connection_id: string;
  connection_revision: number;
  drop_id: string;
  count: number;
};
export type ImageStorageUsage = {
  input_bytes: number;
  output_bytes: number;
  pending_bytes: number;
};
export type ScopedErrorEvent = {
  error: PublicError;
  account_id: string | null;
  connection_id: string | null;
  connection_revision: number | null;
};
export type TaskView = {
  partial_preview?: { id: string; preview_url: string; index: number } | null;
  id: string;
  account_id: string;
  connection_id: string;
  connection_revision: number;
  credential_revision: string;
  node_id: string;
  kind: "generation" | "edit";
  requested_model: string;
  requested_model_label?: string | null;
  prompt: string;
  parameters: ImageParameters;
  result_parameters?: ImageResultParameters | null;
  state:
    | "draft"
    | "queued"
    | "sending"
    | "waiting"
    | "saving"
    | "completed"
    | "partially_completed"
    | "save_failed"
    | "cancelled"
    | "failed"
    | "unconfirmed";
  started_at: string | null;
  request_id: string | null;
  result_state: ResultState;
  outcome: string | null;
  charge_state: ChargeState;
  charges: Charge[];
  image_ids: string[];
  local_save_available: boolean;
  error: PublicError | null;
};
export type HistoryImage = {
  id: string;
  title?: string | null;
  task_id: string;
  account_id: string;
  created_at: string;
  requested_model: string;
  observed_model: string | null;
  mime:
    "image/png" | "image/jpeg" | "image/webp" | "image/svg+xml" | "image/gif";
  width: number;
  height: number;
  bytes: number;
  preview_url: string | null;
};
export type RestoreOwner = {
  account_id: string;
  account_label: string;
  panel_origin: string;
  installation_id: string;
};
export type SwitchSnapshot = RestoreOwner & {
  id: string;
  client: ClientKind;
  created_at: string;
  expires_at: string;
  file_count: number;
  state: "available" | "conflict" | "unavailable";
};
export type SettingsView = {
  theme: Theme;
  locale: Locale;
  close_behavior: "platform_default" | "keep_running" | "quit";
  image_disk_limit_bytes: number;
  preview_cache_limit_bytes: number;
  check_updates_on_start: boolean;
};
export type ImagePageKind = "tasks" | "images";
export type ImageHistoryPage = {
  tasks: TaskView[];
  image_history: HistoryImage[];
  image_page: {
    key: string;
    next_tasks: string | null;
    next_images: string | null;
    related_tasks: TaskView[];
    related_images: HistoryImage[];
  };
};
export type BootstrapView = ImageHistoryPage & {
  schema_version: 1;
  state_revision: number;
  source: "local" | "remote" | "synthetic";
  platform: "macos" | "windows" | null;
  pending_authorization: LoginStart | null;
  maintenance_active: boolean;
  in_app_updates: boolean;
  session: SessionView;
  connections: ConnectionView[];
  nodes: NodeView[];
  active_connection_id: string | null;
  clients: ClientView[];
  settings: SettingsView;
  switch_snapshots: SwitchSnapshot[];
};
type ConfigPreviewBase = {
  id: string;
  client: ClientKind;
  target_version: string | null;
  paths: string[];
  impact: string[];
  redacted_diff: string;
  expires_at: string | null;
  can_apply: boolean;
  can_export_import: boolean;
  blocking_reason: string | null;
  claude_configuration_target: {
    app_version: string;
    revision: string;
  } | null;
  codex_configuration_target: {
    cli_version: string;
    // Local configuration qualification, independent of runtime/load evidence.
    revision: string;
  } | null;
  codex_catalog: {
    profile_id: string;
    source_cli_version: string;
    source_sha256: string;
    sha256: string;
    scope_revision: string;
    path: string;
    bytes: number;
    aliases: string[];
    default_alias: string;
    default_reasoning_effort: string | null;
  } | null;
  codex_runtime: {
    state: "unverified" | "verified";
    cli_version: string | null;
    revision: string | null;
  } | null;
};
export type ClaudeRestoreCoordination =
  | "claude_main_preferences_v1"
  | "claude_main_settings_v2"
  | "claude_library_settings_v3";
export type ConfigPreview = ConfigPreviewBase &
  (
    | {
        operation: "apply";
        model_id: string;
        context: {
          account_id: string;
          account_label: string;
          connection_id: string;
          connection_revision: number;
          credential_revision: string;
          api_key?: { id: string; name: string; prefix: string } | null;
          node_id: string;
          node_label: string;
          model_revision: string;
        };
        restore_owner: null;
        restore_source: null;
      }
    | {
        operation: "restore";
        model_id: null;
        context: null;
        restore_owner: RestoreOwner;
        restore_source: {
          snapshot_id: string;
          expires_at: string;
        };
        restore_coordination?: ClaudeRestoreCoordination | null;
      }
  );
export type ConfigResult = {
  client: ClientKind;
  state: "saved" | "restored" | "conflict";
  loaded_state: "restart_required" | "unconfirmed";
  snapshot_id: string | null;
};
export type LoginStart = { request_id: string; expires_at: string };
export type AuthorizationEvent = {
  request_id: string;
  state: "connected" | "denied" | "expired" | "failed" | "cancelled";
  error: PublicError | null;
};
export type DiagnosticsPreview = {
  id: string;
  text: string;
  contains_images: false;
  uploaded: false;
};
export type StartupNotice =
  | { reason: "required"; version: string }
  | { reason: "newer" | "invalid" | "unavailable"; version: null };
export type UpdateView = {
  status:
    | "disabled"
    | "up_to_date"
    | "available"
    | "downloading"
    | "verified"
    | "blocked"
    | "failed";
  current_version: string;
  version: string | null;
  reason: string | null;
};
export type UpdateProgress = {
  request_id: string;
  phase: "downloading" | "preparing";
  downloaded_bytes: number;
  total_bytes: number | null;
};
export type MenubarDestination =
  "home" | "settings" | "usage" | "images" | "access" | "codex" | "claude";
export type MenubarRequest =
  | { action: "ready" | "hide" | "menu" }
  | { action: "motion"; enabled: boolean }
  | { action: "resize"; height: number }
  | { action: "open_image_task"; task_id: string }
  | { action: "open"; destination: MenubarDestination };
export interface IpcCommands {
  list_api_keys: { args: ApiKeyQuery; result: ApiKeyPage };
  get_api_key: { args: KeyReference; result: ApiKeyView };
  mutate_api_key: { args: ApiKeyMutation; result: KeyMutationResult };
  recover_api_key_operation: { args: KeyScope; result: KeyMutationResult };
  select_api_key: { args: KeyReference; result: BootstrapView };
  reveal_api_key: { args: KeyReference; result: RevealedApiKey };
  copy_api_key: { args: KeyReference; result: null };
  menubar_control: { args: MenubarRequest; result: null };
  read_usage_summary: { args: UsageQuery; result: UsageSummary };
  list_usage_records: { args: UsageQuery; result: UsagePage };
  startup_upgrade: {
    args: "inspect" | "download" | "retry" | "exit";
    result: StartupNotice;
  };
  bootstrap: { args: Record<string, never>; result: BootstrapView };
  start_login: { args: Record<string, never>; result: LoginStart };
  cancel_login: { args: { request_id: string }; result: BootstrapView };
  refresh_account: {
    args: {
      connection_id: string;
      expected_revision: number;
      reconcile_images?: boolean;
    };
    result: BootstrapView;
  };
  logout: { args: { connection_id: string }; result: BootstrapView };
  select_node: {
    args: { connection_id: string; node_id: string; expected_revision: number };
    result: BootstrapView;
  };
  list_models: {
    args: { connection_id: string; cached?: boolean; sync_catalog?: boolean };
    result: ModelView[];
  };
  probe_nodes: {
    args: {
      connection_id: string;
      expected_revision: number;
      node_ids: string[];
      probe_id: string;
    };
    result: NodeLatencyView[];
  };
  cancel_node_probes: { args: { probe_id: string }; result: null };
  preview_client_config: {
    args: {
      connection_id: string;
      expected_revision: number;
      client: ClientKind;
      claude_mapping?: ClaudeModelMapping;
    };
    result: ConfigPreview;
  };
  discard_config_preview: { args: { preview_id: string }; result: null };
  apply_client_config: {
    args: { preview_id: string; confirmed: true };
    result: ConfigResult;
  };
  export_claude_import: {
    args: { preview_id: string; confirmed: true };
    result: { saved: boolean };
  };
  preview_restore: {
    args: {
      snapshot_id: string;
      coordination?: ClaudeRestoreCoordination;
    };
    result: ConfigPreview;
  };
  restore_client_config: {
    args: { preview_id: string; confirmed: true };
    result: ConfigResult;
  };
  select_image_inputs: {
    args: {
      connection_id: string;
      expected_revision: number;
      remaining: number;
      drop_id?: string;
      purpose?: "mask" | "markup";
    };
    result: ImageInput[];
  };
  release_image_inputs: {
    args: { account_id: string; connection_id: string; input_ids: string[] };
    result: null;
  };
  image_storage_usage: {
    args: Record<string, never>;
    result: ImageStorageUsage;
  };
  list_image_history: {
    args: { kind: ImagePageKind; key: string; cursor: string };
    result: ImageHistoryPage;
  };
  create_image_task: {
    args: {
      connection_id: string;
      expected_revision: number;
      model_id: string;
      prompt: string;
      parameters: ImageParameters;
      input_ids: string[];
      mask_input_id?: string | null;
      markup_input_id?: string | null;
    };
    result: TaskView;
  };
  cancel_image_task: { args: { task_id: string }; result: TaskView };
  retry_local_save: { args: { task_id: string }; result: TaskView };
  save_image_as: { args: { image_id: string }; result: { saved: boolean } };
  copy_image: { args: { image_id: string }; result: { copied: boolean } };
  delete_history: {
    args: { image_ids: string[]; confirmed: true };
    result: { deleted: number };
  };
  use_history_as_input: {
    args: {
      image_id: string;
      connection_id: string;
      expected_revision: number;
    };
    result: ImageInput;
  };
  rename_history_image: {
    args: { image_id: string; title: string };
    result: HistoryImage;
  };
  refresh_image_inputs: {
    args: {
      connection_id: string;
      expected_revision: number;
      input_ids: string[];
    };
    result: ImageInput[];
  };
  update_settings: {
    args: { patch: Partial<SettingsView> };
    result: SettingsView;
  };
  prepare_diagnostics: {
    args: Record<string, never>;
    result: DiagnosticsPreview;
  };
  export_diagnostics: {
    args: { preview_id: string };
    result: { saved: boolean };
  };
  check_update: { args: Record<string, never>; result: UpdateView };
  download_update: {
    args: { version: string; confirmed: true; request_id: string };
    result: UpdateView;
  };
  cancel_update_download: {
    args: { request_id: string };
    result: null;
  };
  install_update: {
    args: { version: string; confirmed: true };
    result: UpdateView;
  };
}
