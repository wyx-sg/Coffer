# Coffer v2 Quickstart Demo (15s CLI recording via Charmbracelet VHS)
# Install VHS: brew install vhs
# Record:      vhs docs/demos/quickstart.tape

Output docs/demos/quickstart.gif

Set Shell "zsh"
Set FontFamily "JetBrains Mono"
Set FontSize 15
Set Width 1040
Set Height 560
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 40ms

# 1. On-demand tool discovery (zero idle schema tax)
Type "# 1. Discover tools on demand via CJK/EN BM25"
Enter
Sleep 400ms
Type "coffer tool search 'github issue' --limit 3"
Enter
Sleep 1800ms

# 2. Safe redacted dry-run preview (zero network traffic, zero plaintext secrets)
Type "# 2. Preview exact request with redacted secrets (--dry-run)"
Enter
Sleep 400ms
Type "coffer tool call github:get_issue --dry-run --args '{\"owner\":\"wyx-sg\",\"repo\":\"Coffer\",\"issue_number\":1}'"
Enter
Sleep 2000ms

# 3. Destructive action intercepted before execution (exit code 3 -> Touch ID required)
Type "# 3. Destructive calls fail closed until approved via Touch ID"
Enter
Sleep 400ms
Type "coffer tool call github:delete_release --env live --args '{\"owner\":\"wyx-sg\",\"repo\":\"Coffer\",\"release_id\":42}'; echo \"exit=$?\""
Enter
Sleep 2200ms

# 4. Local LLM proxy token & cache-hit telemetry
Type "# 4. Inspect today's local proxy token & cache-hit telemetry"
Enter
Sleep 400ms
Type "coffer usage --since 24h"
Enter
Sleep 2500ms
