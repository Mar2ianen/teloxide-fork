#pragma once

#include "td/telegram/DialogId.h"
#include "td/telegram/FormattedDate.h"
#include "td/telegram/LinkManager.h"
#include "td/telegram/MessageEntity.h"
#include "td/utils/utf8.h"

#include <chrono>
#include <cstdint>
#include <sstream>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

// The protocol adapter exposes actual upstream operations; it is not a second
// implementation of Telegram semantics.
//
// Lane 2 (typed internal links) is NOT exposed here: get_link_info and
// parse_t_me_link_query are private, and the public parse_internal_link
// drags the full DialogManager/Global/Scheduler link closure into the
// oracle binary. A 2026-12-15 probe of the one cheaper public seam,
// LinkManager::get_message_link_info (already in the linked LinkManager
// TU), also failed to link: via get_link_info it pulls in
// td::Scheduler::context() and td::Global::get_option_string(...).
// See corpus-417.README.md; lane 2 stays unsupported until an
// upstream-supported entry point or a full-library link exists.
using Reply = std::pair<int, std::string>;

inline unsigned date_flags(const td::FormattedDate& date) {
    // Observe the semantic flags through upstream equality and the public
    // test constructor, without parsing a debug string or using private data.
    for (unsigned flags = 0; flags < 64; ++flags) {
        if (date == td::FormattedDate(date.get_date(), static_cast<td::int32>(flags))) {
            return flags;
        }
    }
    throw std::runtime_error("unknown FormattedDate flag representation");
}

inline std::string hex_text(const std::string& value) {
    constexpr char digits[] = "0123456789abcdef";
    std::string result;
    result.reserve(value.size() * 2);
    for (unsigned char c : value) {
        result.push_back(digits[c >> 4]);
        result.push_back(digits[c & 15]);
    }
    return result;
}

#ifdef WITH_TBA_ORACLE
Reply tba_request(const std::string& op, std::string input);
#endif

inline Reply primitive_request(const std::string& request) {
    const auto split = request.find('\n');
    if (split == std::string::npos) return {2, "missing operation separator"};
    const auto op = request.substr(0, split);
    const auto input = request.substr(split + 1);
    if (op == "user") {
        auto id = td::LinkManager::get_link_user_id(input);
        return {0, std::to_string(id.get())};
    }
    if (op == "emoji") {
        auto result = td::LinkManager::get_link_custom_emoji_id(input);
        if (result.is_error()) return {1, result.error().message().str()};
        return {0, std::to_string(result.ok().get())};
    }
    if (op == "date") {
        auto result = td::LinkManager::get_link_formatted_date(input);
        if (result.is_error()) return {1, result.error().message().str()};
        return {0, std::to_string(result.ok().get_date()) + " " +
                       std::to_string(date_flags(result.ok()))};
    }
    if (op == "dialog") {
        std::istringstream parser(input);
        td::int64 id;
        char extra;
        if (!(parser >> id) || parser >> extra) return {2, "invalid dialog request"};
        switch (td::DialogId(id).get_type()) {
            case td::DialogType::None: return {0, "none"};
            case td::DialogType::User: return {0, "user"};
            case td::DialogType::Chat: return {0, "group"};
            case td::DialogType::Channel: return {0, "channel"};
            case td::DialogType::SecretChat: return {0, "secret"};
        }
        return {2, "unknown dialog type"};
    }
    if (op == "utf16" || op == "utf16-bench") {
        const auto boundary = input.find('\n');
        if (boundary == std::string::npos) return {2, "missing UTF-16 request header"};
        std::istringstream parser(input.substr(0, boundary));
        const auto text = input.substr(boundary + 1);
        if (!td::check_utf8(text)) return {2, "invalid UTF-8 test input"};
        const auto units = td::utf8_utf16_length(text);
        unsigned repeats = 1, count = 1;
        if (op == "utf16-bench" && (!(parser >> repeats >> count) ||
                repeats == 0 || repeats > 10000 || count == 0 || count > 256)) {
            return {2, "invalid benchmark size"};
        }
        // Guard the upstream truncate/substr preconditions before calling them.
        // This is input validation only, not the expected byte-range computation.
        std::vector<bool> aligned(units + 1, false);
        aligned[0] = true;
        size_t position = 0;
        for (auto p = reinterpret_cast<const unsigned char*>(text.data()),
                  last = p + text.size(); p != last;) {
            td::uint32 scalar;
            p = td::next_utf8_unsafe(p, &scalar);
            position += scalar > 0xffff ? 2 : 1;
            if (position > units) return {2, "inconsistent UTF-16 length"};
            aligned[position] = true;
        }
        if (position != units) return {2, "inconsistent UTF-16 length"};
        std::vector<std::pair<size_t, size_t>> ranges;
        for (unsigned i = 0; i < count; ++i) {
            size_t start, length;
            if (!(parser >> start >> length) || start > units || length > units - start) {
                return {2, "range outside shared domain"};
            }
            if (!aligned[start] || !aligned[start + length]) {
                return {2, "range not scalar-aligned"};
            }
            ranges.emplace_back(start, length);
        }
        char extra;
        if (parser >> extra) return {2, "extra range parameters"};
        if (op == "utf16") {
            auto [start, length] = ranges.front();
            auto prefix = td::utf8_utf16_truncate(text, start);
            auto end = td::utf8_utf16_truncate(text, start + length);
            auto part = td::utf8_utf16_substr(text, start, length);
            return {0, std::to_string(units) + " " + std::to_string(prefix.size()) +
                           " " + std::to_string(end.size()) + " " + hex_text(part.str())};
        }
        // No transport, input generation or validation in the timed region.
        // TDLib is compiled in a separate TU without LTO.
        auto run = [&](unsigned rounds) {
            uint64_t checksum = 0;
            for (unsigned i = 0; i < rounds; ++i) {
                for (auto [start, length] : ranges) {
                    checksum += td::utf8_utf16_truncate(text, start).size();
                    checksum += td::utf8_utf16_truncate(text, start + length).size();
                }
            }
            return checksum;
        };
        auto warm = run(1);
        auto begin = std::chrono::steady_clock::now();
        auto checksum = run(repeats);
        auto elapsed = std::chrono::duration_cast<std::chrono::nanoseconds>(
            std::chrono::steady_clock::now() - begin).count();
        if (checksum != warm * repeats) return {2, "benchmark checksum differs"};
        return {0, std::to_string(elapsed) + " " + std::to_string(checksum)};
    }
    if (op == "entities") {
        // Native text-entity discovery lane (#417): upstream
        // find_entities over raw text; offsets/lengths are UTF-16 code
        // units, matching Telegram's entity coordinates.
        if (!td::check_utf8(input)) return {2, "invalid UTF-8 test input"};
        auto entities = td::find_entities(input, false, false);
        std::ostringstream out;
        using Type = td::MessageEntity::Type;
        for (auto &e : entities) {
            std::string kind;
            switch (e.type) {
                case Type::Mention: kind = "mention"; break;
                case Type::Hashtag: kind = "hashtag"; break;
                case Type::BotCommand: kind = "bot_command"; break;
                case Type::Url: kind = "url"; break;
                case Type::EmailAddress: kind = "email"; break;
                case Type::Cashtag: kind = "cashtag"; break;
                case Type::BankCardNumber: kind = "bank_card"; break;
                case Type::PhoneNumber: kind = "phone"; break;
                case Type::TonAddress: kind = "ton_address"; break;
                case Type::MediaTimestamp: kind = "media_timestamp"; break;
                // Preserve the identity of any type this probe does not name
                // (e.g. a future find_entities kind) instead of silently
                // collapsing distinct types into one "other" bucket. The
                // integer is the upstream MessageEntity::Type enumerator.
                default:
                    kind = "other_" + std::to_string(static_cast<int>(e.type));
                    break;
            }
            out << kind << ' ' << e.offset << ' ' << e.length;
            if (e.type == Type::MediaTimestamp) {
                out << ' ' << e.media_timestamp;
            }
            if (e.type == Type::Url || e.type == Type::TextUrl) {
                out << ' ' << hex_text(e.argument);
            }
            out << '\n';
        }
        return {0, out.str()};
    }
#ifdef WITH_TBA_ORACLE
    if (op == "tba-command" || op == "tba-entity" || op == "tba-passport-unspecified" ||
        op == "tba-invoice-prices" || op == "tba-shipping-prices")
        return tba_request(op, input);
#endif
    return {2, "unknown or unavailable primitive operation: " + op};
}
