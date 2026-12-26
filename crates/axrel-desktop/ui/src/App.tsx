import { ToastProvider } from "@/components/ui/toast";
import { AppShell } from "@/components/AppShell";

export function App() {
  return (
    <ToastProvider>
      <AppShell />
    </ToastProvider>
  );
}
