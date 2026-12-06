import { MockBadge } from "../chrome/MockBadge";

function projectFrom(search: string): string {
  return new URLSearchParams(search).get("project") || "jarvis";
}

/**
 * Rail entry for the terminal wall. The daemon owns real sessions on /control-room.
 * This page does not attach to them and does not draw stand-in terminals.
 */
export function ControlRoomStub({ search }: { search: string }) {
  const project = projectFrom(search);
  return (
    <main className="board-page control-room" data-control-room="">
      <header className="topbar" data-topbar="">
        <h1>Control Room</h1>
        <MockBadge />
        <a href={`/board?project=${encodeURIComponent(project)}`}>Board</a>
        <p className="stream" data-wall="disconnected">
          {project} · terminal wall not connected
        </p>
      </header>
      <section className="control-body" aria-label="Terminal wall">
        <div className="empty-state" data-empty="wall">
          <p className="empty-title">No live sessions</p>
          <p>
            The wall is not attached to the daemon. Open a card on the board to use a real terminal,
            diff, and timeline once that card has a workspace.
          </p>
        </div>
        <ul className="control-facts">
          <li>No session list is invented on this page.</li>
          <li>Waiting prompts are not detected here.</li>
          <li>Remote hosts and port conflicts are not shown.</li>
        </ul>
      </section>
    </main>
  );
}
