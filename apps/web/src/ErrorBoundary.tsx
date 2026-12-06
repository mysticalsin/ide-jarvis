import { Component, type ErrorInfo, type ReactNode } from "react";

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

/** Catches a render failure and shows it. The fallback has no board and no agents. */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error("Jarvis UI error", error.message, info.componentStack);
  }

  render(): ReactNode {
    if (this.state.error) {
      return (
        <main className="error-boundary" data-error-boundary="" role="alert">
          <h1>Jarvis hit an error</h1>
          <p data-error-message="">{this.state.error.message}</p>
          <button type="button" data-error-reload="" onClick={() => window.location.reload()}>
            Reload
          </button>
        </main>
      );
    }
    return this.props.children;
  }
}
