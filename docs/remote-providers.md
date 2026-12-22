# Optional remote providers

Vega and Lyra are local-first: local llama.cpp is the default, and remote
providers are hidden until you explicitly opt in.

## Lyra

1. Open **Settings → Remote providers**.
2. Enable **Allow remote providers**.
3. Pick a built-in provider from the sidebar, or use **Model providers** to
   add custom OpenAI-compatible providers and models. Use **Test provider** in
   a custom-provider form or **Test current provider** in Remote settings to
   validate the endpoint, model, protocol, and key.
4. Add built-in provider keys to the secrets file shown in Settings. Custom
   provider keys are stored in the desktop keychain.
5. Restart Lyra when prompted to apply the provider selection.

Enable **Stop local llama-server while using a remote provider** to stop the
local model service when the active provider is remote. It starts again when
returning to the local provider. A running chat is not interrupted.

Remote profile choices are also available in the profile dropdown. Turning
remote providers off resets the provider selection to Local llama.cpp and
prefers a local profile; restart Lyra to return to fully local operation.

## Vega

1. Open **Settings → Remote providers**.
2. Enable **Allow remote providers**.
3. Choose a built-in provider or **Custom OpenAI-compatible**, or use
   **Custom providers → Manage…** to add custom OpenAI-compatible providers,
   discover models, reorder providers/models, and save keys in the desktop
   keychain.
   Use **Test** to send one minimal non-streaming chat request and validate the
   endpoint, model, protocol, and key.
4. Pick a **Managed profile** to use a custom-provider profile instead of the
   compact endpoint/model fields. Saving persists the selected profile.
5. Save the endpoint, model, and optional API key. The key is stored in the
   desktop keychain; the secrets file is also shown in Settings.
6. New chat requests use the remote provider/profile while remote mode is
   enabled.
7. Enable **Stop local llama-server while remote mode is enabled** to stop the
   local service while remote mode is active and start it again when returning
   to local mode.

Turning remote mode off returns new sends to local llama.cpp.

## Privacy and defaults

Local-only mode remains the default. Enabling remote providers permits chat
content, prompts, and tool calls to leave the machine for the selected
provider. The built-in provider list and provider-manager endpoints stay
hidden while local-only mode is active. The provider connection test sends one
minimal prompt and is only available while remote providers are enabled.
