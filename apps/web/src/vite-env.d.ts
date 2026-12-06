/// <reference types="vite/client" />

export {};

declare global {
  interface ImportMetaEnv {
    readonly VITE_JARVIS_UNIVERSE?: string;
    /** Absolute jarvisd URL baked into a production build. Empty uses same-origin `/v1`. */
    readonly VITE_JARVISD_URL?: string;
    readonly VITE_JARVIS_COST_TELEMETRY?: string;
  }

  interface Performance {
    memory?: {
      usedJSHeapSize: number;
      totalJSHeapSize: number;
      jsHeapSizeLimit: number;
    };
  }
}
