// src/components/shell/redirects.tsx — the redirects the route table needs a component for.
import { Navigate, useLocation } from "react-router-dom";

import { LANDING_PATH } from "@/lib/navigation";

/** `/settings` opens the modal on General, keeping the page underneath. */
export function SettingsIndexRedirect() {
  const { state } = useLocation();
  return <Navigate to="/settings/general" replace state={state} />;
}

/** `/` opens the first sidebar page (Overview is gone). */
export function LandingRedirect() {
  return <Navigate to={LANDING_PATH} replace />;
}
