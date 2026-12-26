// src/components/brand/AxrelMark.tsx — the Axrel X1 (Sculpted Relay Blades) brand mark.
//
// Two bevelled axis blades in currentColor (titanium/ink) crossed with two relay
// blades in accent indigo, pivoted around a 45° diamond axis hub with a luminous core.
// Pass `monochrome` for single-ink contexts (muted footers, embossed surfaces).
import { cn } from "@/lib/utils";

interface AxrelMarkProps {
  /** Rendered size in px (default 22, the sidebar size). */
  size?: number;
  /** Render all four blades and hub in currentColor instead of accent indigo. */
  monochrome?: boolean;
  className?: string;
}

export function AxrelMark({ size = 22, monochrome = false, className }: AxrelMarkProps) {
  const relayClass = monochrome ? "fill-current opacity-75" : "fill-accent";
  const hubStrokeClass = monochrome ? "stroke-current" : "stroke-accent";

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden
      data-axrel-mark=""
      className={cn("shrink-0 text-text", className)}
    >
      {/* Top-Left & Bottom-Right axis blades */}
      <path d="M3.4 5.5 L5.5 3.4 L10.1 8.0 L8.0 10.1 Z" fill="currentColor" />
      <path d="M16.0 13.9 L20.6 18.5 L18.5 20.6 L13.9 16.0 Z" fill="currentColor" />

      {/* Bottom-Left & Top-Right relay blades */}
      <path d="M3.4 18.5 L8.0 13.9 L10.1 16.0 L5.5 20.6 Z" className={relayClass} />
      <path d="M13.9 8.0 L18.5 3.4 L20.6 5.5 L16.0 10.1 Z" className={relayClass} />

      {/* Center 45° diamond axis hub + bright core */}
      <rect
        x="9.5"
        y="9.5"
        width="5"
        height="5"
        rx="1.2"
        transform="rotate(45 12 12)"
        className={cn("fill-surface-raised", hubStrokeClass)}
        strokeWidth="1.25"
      />
      <circle cx="12" cy="12" r="1.25" className={monochrome ? "fill-current" : "fill-accent"} />
    </svg>
  );
}
