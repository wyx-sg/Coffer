import { getLanguage, tr } from "@/i18n";

const ZH_ERROR_CODE_MESSAGES: Record<string, string> = {
  daemon_unreachable: "无法连接 Axrel 守护进程",
  ipc_bridge_unavailable: "Tauri IPC 桥不可用",
  invalid_daemon_response: "守护进程返回了无法解析的响应",
  presence_denied: "未通过 Touch ID / 系统认证",
  presence_unavailable: "当前环境无法完成 Touch ID 认证",
  presence_timeout: "认证超时",
  presence_busy: "已有认证正在进行",
  presence_rate_limited: "认证请求过于频繁，请稍后再试",
  approval_required: "需要人工审批",
  qualification_required: "需要先完成审批",
  key_differs: "本机主密钥指纹与保管库不一致，请先完成配对或导入备份",
  policy_tampered: "本地安全策略完整性校验失败，已安全熔断",
  sync_trust_tampered: "本地受信任设备列表完整性校验失败，请重新配对设备",
  peer_not_authorized: "此操作仅允许在已签名的 Axrel.app 中执行",
  revision_conflict: "配置版本已变化，请刷新后重试",
  backup_decrypt_failed: "无法解密备份，请检查口令和文件完整性",
  backup_read_failed: "无法读取备份文件",
  backup_write_failed: "无法写入备份文件",
  invalid_backup: "不是有效的 .cfk 备份文件",
  invalid_master_key: "备份中没有有效的 32 字节主密钥",
  file_exists: "目标文件已存在",
  secret_not_found: "密钥不存在",
  secret_set_failed: "无法保存密钥",
  invalid_secret_ref: "密钥引用格式无效",
  key_export_failed: "无法导出主密钥备份",
  keychain_unavailable: "当前环境无法访问钥匙串",
  invalid_remote_url: "远端地址无效",
  sync_not_configured: "本机尚未设置同步",
  sync_remote_unreachable: "无法连接远端",
  sync_offline: "远端暂时不可达",
  sync_auth_failed: "Git 认证失败",
  sync_head_changed: "同步状态已变化，请刷新后重试",
  sync_path_tracked: "该文件已被 Git 跟踪",
  sync_file_missing: "文件已不存在",
  sync_not_a_file: "目标不是普通文件",
  sync_unsafe_path: "路径不安全",
  remote_rewritten: "远端历史被改写",
  unverified_changes: "远端包含未验证的提交",
  remote_too_new: "远端使用的 Axrel 版本更新",
  remote_vault_meta_invalid: "远端的 vault.toml 格式无效",
  vault_id_mismatch: "远端属于另一个 Axrel 保管库",
  conflict_not_found: "冲突已处理或不存在",
  conflict_undo_unavailable: "无法撤销：冲突状态已变化",
  hold_not_found: "暂扣项已处理或已移除",
  machine_not_found: "机器不存在",
  commit_not_found: "提交不存在",
  not_axrel_vault: "这个仓库不是 Axrel 保管库",
  remote_empty: "远端仓库为空",
  remote_not_empty: "远端仓库不为空",
  v1_sync_unsupported: "这是 v1 的 Axrel 同步仓库",
  join_plan_missing: "没有可用的加入预览",
  join_plan_mismatch: "加入预览与当前远端不匹配",
  join_plan_expired: "加入预览已过期",
  remote_moved: "远端在预览后发生了变化",
  vault_in_cloud_folder: "保管库位于云同步文件夹中",
  sync_git_missing: "需要 Git 2.40+",
  google_oauth_failed: "Google 授权失败",
};

const ZH_TEXT: Record<string, string> = {
  "Remote URL is required": "请输入远端 URL",
  "Remote check failed": "远端检查失败",
  "Could not set remote": "无法设置远端",
  "Initial sync failed": "首次同步失败",
  "Join preview failed": "无法预览加入",
  "Join failed": "加入失败",
  "Sync failed": "同步失败",
  "Pause failed": "暂停失败",
  "Resume failed": "恢复失败",
  "Hold action failed": "暂扣操作失败",
  "Stop syncing failed": "停止同步失败",
  "Rename failed": "重命名失败",
  "Forget failed": "移除机器失败",
  "Move to secret failed": "移入密钥失败",
  "Resolve failed": "处理冲突失败",
  "Undo failed": "撤销失败",
  "Export failed": "导出失败",
  "Could not update this file": "无法更新该文件",
  "Could not open file": "无法打开文件",
  "Remote update failed": "更新远端失败",
  "Sync needs attention": "同步需要处理",
  "Retry sync or inspect the remote settings": "请重试同步或检查远端设置",
  "Already up to date": "已是最新",
  "Refresh the Sync page": "请刷新同步页面",
  "Check ~/.axrel/vault permissions": "请检查 ~/.axrel/vault 权限",
  "Check local/sync permissions": "请检查 local/sync 权限",
  "Check ~/.axrel/local/sync permissions": "请检查 ~/.axrel/local/sync 权限",
  "Check vault permissions": "请检查保管库权限",
  "Check ~/.axrel/vault/.axrel permissions": "请检查 ~/.axrel/vault/.axrel 权限",
  "Check git is installed (2.40+) and ~/.axrel/vault is a valid Git repository":
    "请检查已安装 Git（2.40+）且 ~/.axrel/vault 是有效的 Git 仓库",
  "Retry sync": "请重试同步",
  "Retry sync in a moment": "请稍后重试同步",
  "Inspect ~/.axrel/vault with Git": "请使用 Git 检查 ~/.axrel/vault",
  "Check the remote URL and credentials, then retry from Sync": "请检查远端 URL 和凭据，然后从同步页面重试",
  "Check your SSH key or git credential helper; Axrel does not store remote tokens":
    "请检查 SSH 密钥或 git 凭据助手；Axrel 不保存远端 token",
  "Changes stay saved locally and sync when you are back online": "改动会保存在本地，恢复联网后继续同步",
  "Inspect the remote URL and retry": "请检查远端 URL 后重试",
  "Update Axrel on this Mac, then retry sync": "请在此 Mac 上更新 Axrel 后重试同步",
  "Move ~/.axrel/vault outside cloud-synced folders": "请将 ~/.axrel/vault 移出云同步文件夹",
  "Install or upgrade Git, then retry": "请安装或升级 Git 后重试",
  "Set an SSH or HTTPS remote without embedded credentials": "请设置不含内嵌凭据的 SSH 或 HTTPS 远端",
  "Point origin at the vault repository created for this vault": "请将 origin 指向为此保管库创建的仓库",
  "Import the key backup (.cfk) from another Mac": "请从另一台 Mac 导入密钥备份（.cfk）",
  "Import the matching key backup (.cfk) in Settings › Security, then retry":
    "请在 设置 › 安全 中导入匹配的密钥备份（.cfk）后重试",
  "Open Sync → Not synced for details": "请打开 同步 → 未同步 查看详情",
  "Open Sync → Needs you": "请打开 同步 → 需要你处理",
  "Run Sync now": "请点击立即同步",
  "Resume auto sync from Sync": "请在同步页面恢复自动同步",
  "Open Sync to start or join a vault": "请打开同步以开始或加入保管库",
  "Reload the Sync page and try again": "请刷新同步页面后重试",
  "Retry remote check": "请重试远端检查",
  "Start Axrel.app or run `axrel daemon` first": "请先启动 Axrel.app 或运行 `axrel daemon`",
  "Retry and complete Touch ID or system authentication": "请重试并完成 Touch ID 或系统认证",
  "Run from a signed Axrel.app Aqua session or interactive tty": "请在已签名的 Axrel.app 图形会话或交互式终端中运行",
  "Wait a minute before asking for Touch ID again": "请等待一分钟后再请求 Touch ID",
  "Finish or dismiss the existing Touch ID prompt, then retry": "请完成或关闭当前的 Touch ID 提示后重试",
  "Check the vault permissions": "请检查保管库权限",
  "Use keep, other, edited or delete": "请使用 keep、other、edited 或 delete",
  "Use another action for this hold": "请对此暂扣项选择其他操作",
  "Check ~/.axrel/backups permissions": "请检查 ~/.axrel/backups 权限",
  "Check ~/.axrel/vault/.git/info permissions": "请检查 ~/.axrel/vault/.git/info 权限",
  "Check ~/.axrel/vault/.git/info": "请检查 ~/.axrel/vault/.git/info",
  "Check temporary directory permissions": "请检查临时目录权限",
  "Check git is installed": "请检查已安装 Git",
  "Check the remote repository": "请检查远端仓库",
  "Check the remote repository.": "请检查远端仓库。",
  "Refresh the Sync page; the file may have moved": "请刷新同步页面；文件可能已移动",
  "Choose a file listed under Not synced": "请选择“未同步”列表中的文件",
  "Removing a tracked file everywhere needs a deletion review; keep this Mac's file outside the vault instead":
    "要从所有机器移除已跟踪文件，需要先经过删除审查；请将此文件保留在保管库之外",
};

const ZH_PATTERNS: Array<[RegExp, string]> = [
  [/^Conflict (.+) was already resolved or removed$/, "冲突 {0} 已处理或已移除"],
  [/^Unknown conflict choice: (.+)$/, "未知的冲突处理选项：{0}"],
  [/^No recent Undo is available for conflict (.+)$/, "冲突 {0} 没有可用的撤销"],
  [/^Hold (.+) was already handled or removed$/, "暂扣项 {0} 已处理或已移除"],
  [/^Action `(.+)` is not valid for a (.+) hold$/, "操作 `{0}` 不适用于 {1} 类型的暂扣项"],
  [/^Git authentication failed: ([\s\S]+)$/, "Git 认证失败：{0}"],
  [/^Remote is unreachable: ([\s\S]+)$/, "无法连接远端：{0}"],
  [/^Git failed: ([\s\S]+)$/, "Git 失败：{0}"],
  [/^unknown experiment (.*)$/i, "未知的实验开关：{0}"],
  [/^Remote branch `(.+)` was not found$/, "未找到远端分支 `{0}`"],
  [/^(.+) is already tracked in Git history and syncs on every Mac$/, "{0} 已被 Git 历史跟踪，会在每台 Mac 之间同步"],
];

export function localizeDaemonText(text: string | undefined | null): string {
  if (!text) return "";
  if (getLanguage() !== "zh") return text;
  const trimmed = text.trim();
  const exact = ZH_TEXT[trimmed];
  if (exact) return exact;
  for (const [pattern, replacement] of ZH_PATTERNS) {
    const match = pattern.exec(trimmed);
    if (match) {
      return replacement.replace(/\{(\d+)\}/g, (_, idx: string) => match[Number(idx) + 1] ?? "");
    }
  }
  return text;
}

/** Normalize unknown thrown values, including Tauri v2's `Err(String)` rejects. */
export function errorMessage(err: unknown, fallback: string): string {
  if (typeof err === "string") {
    const trimmed = err.trim();
    return trimmed || fallback;
  }
  if (err instanceof Error) {
    const trimmed = err.message.trim();
    return trimmed || fallback;
  }
  if (err && typeof err === "object" && "message" in err) {
    const message = (err as { message?: unknown }).message;
    if (typeof message === "string" && message.trim()) return message.trim();
  }
  return fallback;
}

export function localizeApiError<T extends { message: string; next_action?: string; error_code?: string }>(
  error: T,
): T {
  if (getLanguage() !== "zh") return error;
  const codeMessage = typeof error.error_code === "string" ? ZH_ERROR_CODE_MESSAGES[error.error_code] : undefined;
  const message = codeMessage ?? localizeDaemonText(error.message) ?? error.message;
  const nextAction = error.next_action ? localizeDaemonText(error.next_action) : error.next_action;
  return { ...error, message, ...(nextAction !== undefined ? { next_action: nextAction } : {}) };
}

export function translateApiError(first: unknown, second?: unknown): string {
  const error = second !== undefined ? second : first;
  if (error && typeof error === "object" && "message" in error) {
    const rec = error as { message: unknown; error_code?: unknown; next_action?: unknown };
    if (getLanguage() === "zh" && typeof rec.error_code === "string") {
      const localized = ZH_ERROR_CODE_MESSAGES[rec.error_code];
      if (localized) return localized;
    }
    if (typeof rec.message === "string") return localizeDaemonText(rec.message);
    return String(rec.message);
  }
  return error ? String(error) : tr("Request failed");
}
