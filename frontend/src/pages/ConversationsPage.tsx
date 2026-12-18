// pages/ConversationsPage.tsx — spec chat "Show every channel conversation on the
// Conversations page". `/conversations` lists every channel-originated
// conversation, filtered by search, source and agent in the URL; there is no
// New conversation action, conversation view or reply box. Pressing a row opens
// its session in the preferred terminal.
import { ConversationsIndex } from "@/components/conversations/ConversationsIndex";

export function ConversationsPage() {
  return <ConversationsIndex />;
}
