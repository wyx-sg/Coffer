import { ToastProvider } from "@/components/ui/toast";
import { AppShell } from "@/components/AppShell";
import { MenuBarWindow } from "@/components/MenuBarPopover";
import { useHashLocation } from "@/lib/hooks";

export function App() {
  const { pathname } = useHashLocation();
  return <ToastProvider>{pathname === "/menubar" ? <MenuBarWindow /> : <AppShell />}</ToastProvider>;
}
