import { offlineBannerText, reconnectLabel } from "./daemonLink";
import { useDaemonLink, type DaemonLink } from "./useDaemonLink";

export function DaemonLinkBanner({ link }: { link: DaemonLink }) {
  const text = offlineBannerText(link.state);
  if (!text) return null;
  return (
    <div
      className="offline-banner"
      role="status"
      data-offline-banner=""
      data-link-phase={link.state.phase}
      data-offline-reason={link.state.reason}
    >
      <strong>{text.title}</strong>
      <span data-offline-detail="">{text.detail}</span>
      <button type="button" data-reconnect="" disabled={link.state.probing} onClick={link.reconnect}>
        {reconnectLabel(link.state)}
      </button>
    </div>
  );
}

export function ConnectedOfflineBanner() {
  const link = useDaemonLink();
  return <DaemonLinkBanner link={link} />;
}
