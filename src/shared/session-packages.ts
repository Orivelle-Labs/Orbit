import type { AccountView, SessionPackageStatusView } from "./contracts";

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
  };
}
