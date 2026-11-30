import type { AccountView, Money, SessionPackageStatusView } from "./contracts";
import { formatDecimal, formatMoney } from "./format";

/** Package displays are capped at four decimals; exact ledger strings remain
 * available separately and are never converted through binary floating point. */
export function packageMoney(value: Money | null | undefined) {
  if (!value || value.status !== "known" || value.amount == null)
    return { display: formatMoney(value), exact: null, approximate: false };
  const raw = value.amount;
  if (raw.length > 96 || !/^-?\d+(?:\.\d+)?$/.test(raw))
    return { display: formatMoney(null), exact: null, approximate: false };
  const [whole = "0", fraction = ""] = raw.replace(/^-/, "").split(".");
  const nonzero = /[1-9]/.test(whole + fraction);
  const negative = raw.startsWith("-") && nonzero;
  const prefix = value.currency ?? "";
  const exact = `${prefix} ${raw}`.trim();
  if (nonzero && !/[1-9]/.test(whole + fraction.slice(0, 4)))
    return {
      display: `${prefix} ${negative ? ">-0.0001" : "<0.0001"}`.trim(),
      exact,
      approximate: true,
    };
  const rounded = formatDecimal(raw, 4)!;
  const compact = rounded
    .replace(/(\.\d*?)0+$/, "$1")
    .replace(/\.$/, "")
    .replace(/^-0(?=\.0*$|$)/, "0");
  const approximate = /[1-9]/.test(fraction.slice(4));
  return {
    display: `${approximate ? "≈" : ""}${prefix} ${compact}`.trim(),
    exact,
    approximate,
  };
}

/** Persisted native DTOs may predate the current build. An unknown version
 * never becomes a usable package merely because its cache is still fresh. */
export function supportedSessionPackage(
  row: SessionPackageStatusView,
): boolean {
  if (row.contract == null || row.contract === "session-packages-v1")
    return row.kind === null || ["tokens", "amount", "rate"].includes(row.kind);
  if (
    ![
      "session-packages-v2",
      "session-packages-v3",
      "image-count-packages-v1",
    ].includes(row.contract)
  )
    return false;
  if (row.state === "unavailable" && row.order_id === null) return true;
  if (row.contract === "session-packages-v3")
    return (
      row.kind === "exclusive_account" &&
      row.payg_fallback === false &&
      row.exclusive?.contract === "exclusive-account-v1" &&
      Number.isSafeInteger(row.exclusive.order_revision) &&
      row.exclusive.order_revision > 0
    );
  if (
    row.contract === "image-count-packages-v1" &&
    (row.kind !== "images" || row.budget_basis !== "image_count_only_v1")
  )
    return false;
  if (
    !["session-packages-v2", "image-count-packages-v1"].includes(row.contract)
  )
    return false;
  return (
    typeof row.payg_fallback === "boolean" &&
    Array.isArray(row.models) &&
    !!row.review &&
    !!row.chain &&
    ((row.kind === "periodic_tokens" &&
      !!row.period &&
      row.window !== undefined) ||
      (row.kind === "images" && !!row.images))
  );
}

/** A display/pre-submit restriction only. A known unbound Key retains wallet
 * image behavior; an attestation never authorizes package funding itself. */
export function packageMultiImageStreaming(
  rows: readonly SessionPackageStatusView[],
  apiKeyId: string | null | undefined,
  modelSlug: string | null | undefined,
): boolean | null {
  if (!apiKeyId) return rows.length ? false : null;
  const bound = rows.find((row) => row.api_key_id === apiKeyId);
  if (!bound) return null;
  // exclusive-account-v1 rejects multi-image SSE before sending upstream.
  // Do not treat an assigned order as an unbound wallet Key or inherit the
  // image-count contract's optional indexed-finals capability.
  if (
    bound.state !== "unknown" &&
    supportedSessionPackage(bound) &&
    bound.kind === "exclusive_account"
  )
    return false;
  return (
    bound.state !== "unknown" &&
    ["session-packages-v2", "image-count-packages-v1"].includes(
      bound.contract ?? "",
    ) &&
    bound.kind === "images" &&
    bound.models?.some(
      (model) =>
        model.slug === modelSlug &&
        model.image_stream_identity_contract === "indexed-finals-v1",
    ) === true
  );
}

/** Display freshness never grants execution or changes sale prices. */
export function sessionPackageDeadline(
  account: AccountView,
  requestedAt: number,
): number {
  const quote = account.session_package_freshness;
  if (
    !quote ||
    !account.session_package_scope ||
    !Number.isFinite(Date.parse(quote.captured_at ?? "")) ||
    !Number.isSafeInteger(quote.refresh_after_ms) ||
    quote.refresh_after_ms < 0 ||
    quote.refresh_after_ms > 30_000
  )
    return -Infinity;
  const deadline = Math.min(
    Date.parse(quote.expires_at),
    requestedAt + quote.refresh_after_ms,
  );
  return Number.isFinite(deadline) ? deadline : -Infinity;
}

export function unknownSessionPackage(
  row: SessionPackageStatusView,
): SessionPackageStatusView {
  return {
    ...row,
    state: "unknown",
    remaining_tokens: null,
    remaining_amount: null,
    reserved_tokens: null,
    reserved_amount: null,
    concurrency: null,
    rpm: null,
    available_concurrency: null,
    remaining_rpm: null,
    reserved_generations: null,
    reason: null,
    next_step: null,
    retry_at: null,
    payg_fallback: null,
    models: [],
    period: null,
    window: null,
    images: null,
    review: null,
    chain: null,
    budget_basis: null,
    exclusive: null,
  };
}
