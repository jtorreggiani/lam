# Start the interactive Prolog agent in the repository root.
agent:
    @export LAM_HTTP_BRAVE="${LAM_HTTP_BRAVE:-${BRAVE_API_KEY:-}}" \
            LAM_HTTP_FIREWORKS="${LAM_HTTP_FIREWORKS:-${FIREWORKS_API_KEY:-}}" \
            LAM_HTTP_RUNPOD="${LAM_HTTP_RUNPOD:-${RUNPOD_API_KEY:-}}"; \
        unset BRAVE_API_KEY FIREWORKS_API_KEY RUNPOD_API_KEY; \
        exec cargo run --quiet --features agent -- examples/agent/main.pl --execute
