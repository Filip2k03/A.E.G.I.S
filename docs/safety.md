# Safety

The gate is `aegis.safety.policy.assess`. The executor is not called until it returns `safe`, or until a person approves a `confirm`. `blocked` ends the step.

## Blocked

- The focused control’s Accessibility role or subrole contains “Secure”.
- The action is marked `secret`.
- The text looks like an API key, a PEM private key, or a card number.
- The action kind is not one the executor knows.
- Typing that mentions a password when the secure-field check could not run.

The brain does not ask the model to read a password out of a screenshot. The prompt forbids it. That is not a substitute for the gate above.

## Confirmation

Send, submit, delete, pay, purchase, transfer, sign-in, and Command-Delete require a person. So does typing when Accessibility cannot say whether the field is secure.

In the menu-bar app the question is an alert. On the phone it is the Allow / Cancel row. On `aegis once` it is a terminal prompt. With no person attached, including MCP, the answer is no.

`--yes` on `aegis once` approves confirmations. It does not approve a blocked action.

## Stop

Escape twice within 0.6 seconds, the menu command, or `POST /v1/stop` sets the stop flag, cancels pending confirmations, and interrupts speech. The loop checks the flag between actions.

## Capture

`capture.scope = "front_app"` asks the menu bar to filter ScreenCaptureKit to the front application’s windows. The Python `screencapture` fallback is the full display. `capture.private = true` refuses cloud vision, including fallbacks that are not on localhost.

## Background mode

Background mode still clicks. It asks the Mac to warp the pointer back afterward. It does not hide the action from the overlay, and it does not skip confirmation.

## What this does not do

A.E.G.I.S. does not store credentials from the screen, does not include a keylogger, and does not try to work around TCC. If Screen Recording or Accessibility is denied, capture or input fails with an error and the turn stops.
