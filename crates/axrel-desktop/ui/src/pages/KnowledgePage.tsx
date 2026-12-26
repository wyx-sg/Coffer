import { CollectionPage } from "./knowledge/CollectionPage";
import { KnowledgeHome } from "./knowledge/KnowledgeHome";

export function KnowledgePage({ collection }: { collection?: string }) {
  return collection ? <CollectionPage collection={collection} /> : <KnowledgeHome />;
}
