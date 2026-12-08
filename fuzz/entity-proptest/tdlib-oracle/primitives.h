#pragma once

#include "td/telegram/DialogId.h"
#include "td/telegram/FormattedDate.h"
#include "td/telegram/LinkManager.h"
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
#ifdef WITH_TBA_ORACLE
    if (op == "tba-command" || op == "tba-entity") return tba_request(op, input);
#endif
    return {2, "unknown or unavailable primitive operation: " + op};
}
