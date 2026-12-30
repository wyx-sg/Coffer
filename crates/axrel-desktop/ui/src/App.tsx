import { lazy, Suspense } from "react";
import { ToastProvider } from "@/components/ui/toast";
import { useHashLocation } from "@/lib/hooks";

const AppShell = lazy(() => import("@/components/AppShell").then((m) => ({ default: m.AppShell })));
const MenuBarWindow = lazy(() => import("@/components/MenuBarPopover").then((m) => ({ default: m.MenuBarWindow })));

export function App() {
  const { pathname } = useHashLocation();
  return (
    <ToastProvider>
      <Suspense fallback={<div className="h-[100vh] w-[100vw] bg-surface" />}>
        {pathname === "/menubar" ? <MenuBarWindow /> : <AppShell />}
      </Suspense>
    </ToastProvider>
  );
}
