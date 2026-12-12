use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct PublicError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_parameters: Vec<String>,
}
impl PublicError {
    pub fn new(code: &str) -> Self {
        let message = match code {
            "vault_unavailable" => "系统安全存储不可用或访问被拒绝。",
            "credential_missing" => "所需凭据不可用，请在 Orbit 重新登录。",
            "binding_disabled" => "此客户端连接已停用。",
            "connection_conflict" => "连接已经改变，请重新预览。",
            "api_key_management_unavailable" => "Panel 尚不支持此版本的密钥管理，请先更新服务端。",
            "api_key_authorization_required" => "请重新连接账户，授权 Orbit 管理 API Key。",
            "api_key_operation_pending" => "上次密钥操作的结果尚待确认，请先核对该次操作。",
            "api_key_operation_conflict" => "该次密钥操作的内容已改变，请刷新后重试。",
            "api_key_operation_missing" => "没有待核对的密钥操作。",
            "api_key_operation_expired" => "旧操作已过期，请先核对当前密钥列表，再发起新的操作。",
            "api_key_changed" | "orbit_legacy_key_changed" => "密钥信息已经变化，请刷新后重试。",
            "api_key_unavailable" | "orbit_credential_unavailable" => {
                "这把密钥暂不可用，请刷新或选择其他密钥。"
            }
            "api_key_expired" => "请先更新密钥有效期，再进行轮换。",
            "invalid_api_key_request" => "请检查密钥名称、有效期、速度策略与限额设置。",
            "panel_origin_not_allowed" => "此版本仅连接 Orivelle 官方服务，请重新登录。",
            "secure_dns_unavailable" => "安全域名解析失败，请检查网络后重试。",
            "configuration_conflict" => "配置已被其他程序修改，需协调冲突。",
            "schema_unverified" => "Claude 自动写入合同尚未启用；诊断候选仅供核查。",
            "integration_authorization_required" => "此系统集成尚未取得测试授权。",
            "result_unconfirmed" => "请求已发送，结果待确认。请勿自动重新生成。",
            "image_request_timeout" => "等待图片结果超时，请先核对任务状态，勿自动重新生成。",
            "image_parameters_unavailable" => "当前服务尚未配置本次所需的高级图片功能。",
            "image_api_pricing_unavailable" => "高级图片销售价格尚未配置完整，请联系管理员。",
            "pricing_unavailable" => "当前参数对应的图片价格尚未配置完整，请调整参数或联系管理员。",
            "image_input_limit_exceeded" => "所选参考图超过当前可添加的数量。",
            "image_limit_exceeded" => "图片、像素或完整请求超过资源上限。",
            "image_disk_limit" => {
                "预计剩余空间不足，可能无法保存图片。请清理图片或在设置中提高存储上限。"
            }
            "image_access_denied" => "当前账户无权使用此图片模型或操作。",
            "image_rate_limited" => "图片请求已达到额度或频率限制，请稍后查看额度状态。",
            "invalid_image_request" | "unsupported_image_parameter" => {
                "当前模型不支持所选图片参数或参数组合。"
            }
            "invalid_image_material" => "蒙版或标注须为与第一张参考图同尺寸的 PNG 图片。",
            "image_parameters_upgrade_required"
            | "image_metering_upgrade_required"
            | "image_routing_upgrade_required" => "图片服务需要升级以支持本次请求，请联系管理员。",
            "model_unavailable" => "当前图片模型不可用，请刷新模型列表。",
            "insufficient_balance" | "api_key_spending_limit_exceeded" => {
                "可用余额或消费额度不足。"
            }
            "invalid_image_response" | "image_response_incomplete" => {
                "图片响应无效或不完整，请先核对任务状态。"
            }
            "generation_response_failed" => "图片服务未能完成请求，请核对任务状态。",
            "session_package_period_capacity_unavailable" => {
                "整期可用 Token 不足，请核对余量和在途占用。"
            }
            "session_package_window_capacity_unavailable" => {
                "当前短窗可用 Token 不足，请查看恢复时间和在途占用。"
            }
            "session_package_image_capacity_unavailable" => {
                "所选图像档位可用张数不足，请核对余量和在途占用。"
            }
            "session_package_image_tier_not_covered" => "当前套餐不包含所选图像档位。",
            "session_package_image_stream_identity_unavailable" => {
                "当前套餐模型尚不支持多张流式生成，请关闭流式或改为单张。"
            }
            "session_package_review_required" => "套餐有待核对用量，请在优惠活动查看处理状态。",
            "session_package_model_not_covered" | "session_package_model_binding_changed" => {
                "此模型或所选档位不在当前套餐可用范围内。"
            }
            "session_package_not_authorized" => "套餐授权已不可用，请核对共享权限或 Key 绑定。",
            "session_package_not_started" => "套餐尚未生效，请查看生效时间。",
            "session_package_expired" => "套餐已到期。",
            "session_package_exhausted" => "套餐已用尽，请查看恢复或续期状态。",
            "session_package_budget_insufficient" => "可用消费预算不足，套餐不会绕过预算限制。",
            "session_package_generation_in_flight" => "上次生成仍有占用，请先核对执行状态。",
            "session_package_rate_limited" => "套餐并发或频率已达上限，请查看在途占用与恢复时间。",
            "session_package_path_unsupported" => "当前套餐不支持所选调用路径或参数。",
            "session_package_edge_upgrade_required" => "节点需升级后才能使用此套餐，请联系管理员。",
            "exclusive_account_unavailable" | "exclusive_account_reserved" => {
                "独享订单尚未交付、未生效或已结束，请在已购套餐查看状态并联系平台；不会切换钱包或共享账号。"
            }
            "exclusive_account_draining" => "独享账号正在收尾，须由平台确认交接后才能开始新生成。",
            "exclusive_account_assignment_changed"
            | "exclusive_account_handover_incomplete"
            | "exclusive_account_final_binding_changed"
            | "exclusive_account_identity_changed" => {
                "独享账号配号或认证身份已变化，请刷新本单状态并联系平台核验。"
            }
            "exclusive_account_health_unavailable" => {
                "本单账号当前不可用，请联系平台人工处理；不会使用其他账号接续。"
            }
            "exclusive_account_model_unavailable" => {
                "当前模型不在本单账号可交付范围内，请查看订单模型范围。"
            }
            "exclusive_account_member_forbidden" | "exclusive_account_source_conflict" => {
                "此 Key 或会员不符合本单独享授权，请检查当前 Key 与订单绑定。"
            }
            "exclusive_account_edge_upgrade_required" => {
                "节点需升级后才能使用独享账号，请联系平台。"
            }
            "exclusive_account_image_stream_identity_unavailable"
            | "exclusive_image_stream_unavailable" => {
                "本单尚未确认多图流式能力，请改用完整响应或单张流式。"
            }
            "invalid_image" => "图片格式或内容无效。",
            "unsafe_image_content" => "SVG 含有无法安全预览的脚本或外部资源。",
            "unsupported_image_input" => "参考图仅支持 PNG、JPEG 或 WebP；请先转换图片格式。",
            "local_save_failed" => "结果已收到，本地保存失败；仅重试本地保存。",
            "local_result_incomplete" => {
                "本地图片数据缺失或不完整，无法重试保存。请核对任务结果和费用。"
            }
            "update_disabled" => "当前构建没有正式更新信任配置。",
            "update_busy" => "活动任务或凭据 helper 尚未结束，更新已暂停。",
            "update_request_timeout" => "更新请求超时，请检查网络后重试。",
            "update_request_failed" => "更新请求失败，请检查网络后重试。",
            "update_download_cancelled" => "已取消更新下载，可随时重新下载。",
            _ => "操作无法完成，请检查连接或诊断记录。",
        };
        Self {
            code: code.into(),
            message: message.into(),
            unsupported_parameters: vec![],
            retryable: false,
        }
    }
}
impl std::fmt::Display for PublicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}
impl std::error::Error for PublicError {}
pub type Result<T> = std::result::Result<T, PublicError>;
pub fn fail(code: &str) -> PublicError {
    PublicError::new(code)
}
