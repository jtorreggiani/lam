# Start the interactive Prolog agent in the repository root.
agent:
    @export LAM_HTTP_BRAVE="${LAM_HTTP_BRAVE:-${BRAVE_API_KEY:-}}"; unset BRAVE_API_KEY; exec cargo run --quiet --features agent -- examples/agent/main.pl --execute
