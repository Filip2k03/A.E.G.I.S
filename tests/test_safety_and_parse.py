from aegis.agent.parse import extract_json, heuristic_route, plan_from_model, take_sentence
from aegis.safety.policy import assess, esc_triggered, private_capture_allows
from aegis.screen.actions import apple_string, validate_app_name
from aegis.types import Action


def test_password_field_is_blocked():
    risk = assess(Action(kind="type", text="correct horse", reason="fill the form"), focused_secure=True)
    assert risk.level == "blocked"
    keys = assess(Action(kind="key", key="a", reason="type one letter"), focused_secure=True)
    assert keys.level == "blocked"
    paste = assess(
        Action(kind="key", key="v", modifiers=["command"], reason="paste"),
        focused_secure=None,
    )
    assert paste.level == "blocked"
    safe_paste = assess(
        Action(kind="key", key="v", modifiers=["command"], reason="paste the note"),
        focused_secure=False,
    )
    assert safe_paste.level == "safe"


def test_secret_text_is_blocked_even_in_a_normal_field():
    risk = assess(
        Action(kind="type", text="api_key=sk-live-abcdef123456", reason="paste the credential"),
        focused_secure=False,
    )
    assert risk.level == "blocked"


def test_send_requires_confirmation():
    risk = assess(Action(kind="key", key="return", reason="Send the email"), focused_secure=False)
    assert risk.level == "confirm"


def test_ordinary_click_is_safe():
    risk = assess(Action(kind="click", x=10, y=10, reason="Focus the search field"), focused_secure=False)
    assert risk.level == "safe"


def test_unknown_field_still_confirms_typing():
    risk = assess(Action(kind="type", text="quarterly notes", reason="Fill the note"), focused_secure=None)
    assert risk.level == "confirm"


def test_command_delete_confirms():
    risk = assess(
        Action(kind="key", key="delete", modifiers=["command"], reason="Edit the line"),
        focused_secure=False,
    )
    assert risk.level == "confirm"


def test_escape_twice():
    assert esc_triggered([1.0, 1.2], now=1.3, window=0.6)
    assert not esc_triggered([1.0], now=1.2, window=0.6)
    assert not esc_triggered([1.0, 2.0], now=2.1, window=0.6)


def test_private_capture_blocks_cloud_vision():
    assert private_capture_allows(False, private=True, need_vision=True) is False
    assert private_capture_allows(True, private=True, need_vision=True) is True
    assert private_capture_allows(False, private=True, need_vision=False) is True


def test_json_inside_prose():
    raw = 'Sure.\n```json\n{"route":"screen","complexity":"planner","say":""}\n```'
    assert extract_json(raw)["route"] == "screen"


def test_route_and_actions_parse():
    route = plan_from_model('{"route":"delegate","delegate":"grok","complexity":"planner"}', expect="route")
    assert route.delegate == "grok"
    plan = plan_from_model(
        '{"say":"Opening Notes.","done":false,"actions":[{"kind":"open_app","app":"Notes","reason":"requested"}]}',
        expect="act",
    )
    assert plan.actions[0].app == "Notes"
    assert plan.done is False


def test_heuristic_routes():
    assert heuristic_route("Ask Grok to summarise the thread").delegate == "grok"
    assert heuristic_route("click the Save button").route == "screen"
    assert heuristic_route("What is on my calendar today?").route == "reply"


def test_sentence_split():
    sentence, rest = take_sentence("Standing by. The rest follows")
    assert sentence == "Standing by."
    assert rest == "The rest follows"


def test_applescript_escaping():
    assert apple_string('say "hi"\\') == 'say \\"hi\\"\\\\'
    try:
        validate_app_name("No\ntes")
    except ValueError:
        pass
    else:
        raise AssertionError("control character was accepted")
