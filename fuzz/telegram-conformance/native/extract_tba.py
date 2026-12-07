"""Extract one complete, unmodified pure converter from the pinned TBA commit."""
import subprocess
import sys
from pathlib import Path

repo, output = sys.argv[1:]
pin = "5df614c91dab8662cfbb24a501ec89949fdcfebb"
source = subprocess.check_output(
    ["git", "-C", repo, "show", f"{pin}:telegram-bot-api/Client.cpp"], text=True
)
start = "td::Result<td_api::object_ptr<td_api::botCommand>> Client::get_bot_command("
end = "td::Result<td::vector<td_api::object_ptr<td_api::botCommand>>> Client::get_bot_commands("
assert source.count(start) == source.count(end) == 1
body = source[source.index(start):source.index(end)]
assert body.rstrip().endswith("}")
# Only the enclosing declaration/context changes; the official function body is untouched.
Path(output).write_text(
    '#include "td/telegram/td_api.h"\n#include "td/utils/JsonBuilder.h"\n'
    'namespace td_api = td::td_api;\nusing td_api::make_object;\n'
    'struct Client { static td::Result<td_api::object_ptr<td_api::botCommand>> '
    'get_bot_command(td::JsonValue &&value); };\n' + body,
    encoding="utf-8",
)
