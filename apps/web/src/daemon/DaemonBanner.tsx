import type { DaemonBannerState } from "./useEventStream";

export function DaemonBanner({
  banner,
  failedAttempt,
  onReconnect,
}: {
  banner: DaemonBannerState;
  failedAttempt: boolean;
  onReconnect: () => void;
}) {
  if (banner == null) return null;
  const reconnecting = banner === "reconnecting";
  return (
    <div
      className="banner banner-daemon"
      role="status"
      aria-live="polite"
      data-daemon-banner={banner}
      data-reconnect-failed={!reconnecting && failedAttempt ? "yes" : "no"}
    >
      <p>
        {reconnecting
          ? "Reconnecting to jarvisd…"
          : failedAttempt
            ? "Daemon disconnected. jarvisd is offline. The reconnect attempt failed."
            : "Daemon disconnected. jarvisd is offline."}
      </p>
      <button
        type="button"
        data-daemon-reconnect=""
        aria-label="Reconnect to jarvisd"
        disabled={reconnecting}
        onClick={onReconnect}
      >
        Reconnect
      </button>
    </div>
  );
}
