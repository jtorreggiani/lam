# Start the interactive Prolog agent in the repository root.
agent: agent-config
    @export LAM_HTTP_BRAVE="${LAM_HTTP_BRAVE:-${BRAVE_API_KEY:-}}" \
            LAM_HTTP_FIREWORKS="${LAM_HTTP_FIREWORKS:-${FIREWORKS_API_KEY:-}}" \
            LAM_HTTP_RUNPOD="${LAM_HTTP_RUNPOD:-${RUNPOD_API_KEY:-}}"; \
        unset BRAVE_API_KEY FIREWORKS_API_KEY RUNPOD_API_KEY; \
        exec cargo run --quiet --features agent -- languages/prolog/examples/agent/main.pl --execute

# Start the agent with env loaded from .env.schema/.env.local via varlock.
agent-env:
    varlock run -- just agent

# Seed personal presets once. User changes survive subsequent launches.
agent-config:
    @mkdir -p "$HOME/.lam/agent"
    @if [ ! -e "$HOME/.lam/agent/models.json" ]; then cp -n languages/prolog/examples/agent/models.example.json "$HOME/.lam/agent/models.json"; fi
