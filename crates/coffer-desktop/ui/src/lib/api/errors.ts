export function translateApiError(first: unknown, second?: unknown): string {
  const error = second !== undefined ? second : first;
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return error ? String(error) : "Request failed";
}
