"""Generate a test-only TU from pinned, unchanged official method bodies.

The class declaration is a narrow test seam, not the actual server actor.
The full server and its later semantic validation are not exercised.
"""
import hashlib
from pathlib import Path
import sys

source = (Path(sys.argv[1]) / "telegram-bot-api/Client.cpp").read_bytes()
blob = hashlib.sha1(b"blob " + str(len(source)).encode() + b"\0" + source).hexdigest()
if blob != "acba0cb8917b37cd2d8e246e894912603d387e49":
    raise SystemExit("Client.cpp does not match pinned Bot API 10.5")
source = source.decode("utf-8")
names = [
    "get_date_time_formatting_type",
    "get_text_entity_type",
    "get_text_entity",
    "get_bot_command",
    "get_passport_element_type(td::Slice",
    "get_passport_element_hash",
    "get_passport_element_error_source",
    "get_passport_element_error",
]
bodies = []
for name in names:
    signature = name if "(" in name else f"{name}("
    marker = f"Client::{signature}"
    if source.count(marker) != 1:
        raise SystemExit(f"ambiguous extraction: {name}")
    start = source.rfind("\n", 0, source.index(marker)) + 1
    end = source.index("\n}\n", start) + 2
    bodies.append(source[start:end])

prefix = r'''
#include "primitives.h"
#include "td/utils/JsonBuilder.h"
#include "td/utils/logging.h"
#include "td/utils/base64.h"
#include "td/telegram/td_api.h"

namespace telegram_bot_api {
namespace td_api = td::td_api;
using td_api::make_object;
class Client {
public:
    static td::Result<td_api::object_ptr<td_api::DateTimeFormattingType>>
        get_date_time_formatting_type(td::Slice format);
    static td::Result<td_api::object_ptr<td_api::TextEntityType>>
        get_text_entity_type(td::JsonObject& object);
    static td::Result<td_api::object_ptr<td_api::textEntity>>
        get_text_entity(td::JsonValue&& value);
    static td::Result<td_api::object_ptr<td_api::botCommand>>
        get_bot_command(td::JsonValue&& value);
    static td_api::object_ptr<td_api::PassportElementType>
        get_passport_element_type(td::Slice type);
    static td::Result<td::string>
        get_passport_element_hash(td::Slice encoded_hash);
    static td::Result<td_api::object_ptr<td_api::InputPassportElementErrorSource>>
        get_passport_element_error_source(td::JsonObject& object);
    static td::Result<td_api::object_ptr<td_api::inputPassportElementError>>
        get_passport_element_error(td::JsonValue&& value);
};
'''
suffix = r'''
}  // namespace telegram_bot_api

Reply tba_request(const std::string& op, std::string input) {
    namespace api = td::td_api;
    using telegram_bot_api::Client;
    auto parsed = td::json_decode(td::MutableSlice(input));
    if (parsed.is_error()) return {1, parsed.error().message().str()};
    if (op == "tba-passport-unspecified") {
        auto result = Client::get_passport_element_error(parsed.move_as_ok());
        if (result.is_error()) return {1, result.error().message().str()};
        const auto& error = *result.ok();
        if (error.source_->get_id() != api::inputPassportElementErrorSourceUnspecified::ID)
            return {2, "expected the unspecified passport source object"};
        const auto& source =
            static_cast<const api::inputPassportElementErrorSourceUnspecified&>(*error.source_);
        return {0, std::to_string(error.type_->get_id()) + " " + hex_text(source.element_hash_) +
                       " " + hex_text(error.message_)};
    }
    if (op == "tba-command") {
        auto result = Client::get_bot_command(parsed.move_as_ok());
        if (result.is_error()) return {1, result.error().message().str()};
        const auto& command = *result.ok();
        return {0, hex_text(command.command_) + " " + hex_text(command.description_) +
                       " " + (command.is_ephemeral_ ? "1" : "0")};
    }
    auto result = Client::get_text_entity(parsed.move_as_ok());
    if (result.is_error()) return {1, result.error().message().str()};
    if (result.ok() == nullptr) return {0, "ignored"};
    const auto& entity = *result.ok();
    std::string kind;
    std::string payload;
    switch (entity.type_->get_id()) {
        case api::textEntityTypeBold::ID: kind = "bold"; break;
        case api::textEntityTypeItalic::ID: kind = "italic"; break;
        case api::textEntityTypeUnderline::ID: kind = "underline"; break;
        case api::textEntityTypeStrikethrough::ID: kind = "strikethrough"; break;
        case api::textEntityTypeSpoiler::ID: kind = "spoiler"; break;
        case api::textEntityTypeCode::ID: kind = "code"; break;
        case api::textEntityTypeBlockQuote::ID: kind = "blockquote"; break;
        case api::textEntityTypeExpandableBlockQuote::ID: kind = "expandable_blockquote"; break;
        case api::textEntityTypePre::ID: kind = "pre"; break;
        case api::textEntityTypePreCode::ID:
            kind = "pre";
            payload = hex_text(static_cast<const api::textEntityTypePreCode&>(*entity.type_).language_);
            break;
        case api::textEntityTypeTextUrl::ID:
            kind = "text_link";
            payload = hex_text(static_cast<const api::textEntityTypeTextUrl&>(*entity.type_).url_);
            break;
        case api::textEntityTypeMentionName::ID:
            kind = "text_mention";
            payload = std::to_string(static_cast<const api::textEntityTypeMentionName&>(*entity.type_).user_id_);
            break;
        case api::textEntityTypeCustomEmoji::ID:
            kind = "custom_emoji";
            payload = std::to_string(static_cast<const api::textEntityTypeCustomEmoji&>(*entity.type_).custom_emoji_id_);
            break;
        case api::textEntityTypeDateTime::ID: {
            kind = "date_time";
            const auto& date = static_cast<const api::textEntityTypeDateTime&>(*entity.type_);
            auto formatted = td::FormattedDate::get_formatted_date(date.unix_time_, date.formatting_type_);
            if (formatted.is_error()) return {1, formatted.error().message().str()};
            payload = std::to_string(date.unix_time_) + " " + std::to_string(date_flags(formatted.ok()));
            break;
        }
        default: return {2, "unmapped entity kind"};
    }
    return {0, kind + " " + std::to_string(entity.offset_) + " " +
                   std::to_string(entity.length_) + (payload.empty() ? "" : " " + payload)};
}
'''
Path(sys.argv[2]).write_text(prefix + "\n\n".join(bodies) + suffix, encoding="utf-8")
