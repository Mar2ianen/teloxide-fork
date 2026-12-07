// Offline adapter; all Telegram semantics come from pinned upstream functions.
#include "td/telegram/DialogId.h"
#include "td/telegram/LinkManager.h"
#include "td/telegram/MessageEntity.h"
#include "td/utils/utf8.h"
#include "tba-command.inc"
#include <chrono>
#include <cstdint>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

static std::string decode(const std::string &hex) {
    if (hex.size() % 2) throw std::runtime_error("invalid hex");
    std::string result;
    result.reserve(hex.size() / 2);
    for (size_t i = 0; i < hex.size(); i += 2)
        result += static_cast<char>(std::stoul(hex.substr(i, 2), nullptr, 16));
    return result;
}

static std::string hex(const std::string &s) {
    constexpr char digits[] = "0123456789abcdef";
    std::string result;
    result.reserve(s.size() * 2);
    for (unsigned char c : s) {
        result += digits[c >> 4];
        result += digits[c & 15];
    }
    return result;
}

static std::vector<std::string> split(const std::string &line, char sep) {
    std::vector<std::string> out;
    size_t start = 0;
    for (;;) {
        auto end = line.find(sep, start);
        out.push_back(line.substr(start, end - start));
        if (end == std::string::npos) return out;
        start = end + 1;
    }
}

static std::string execute(const std::vector<std::string> &f) {
    const auto &op = f.at(0);
    if (op == "utf16") {
        auto text = decode(f.at(1));
        auto a = td::utf8_utf16_truncate(text, std::stoull(f.at(2))).size();
        auto b = td::utf8_utf16_truncate(text, std::stoull(f.at(3))).size();
        return std::to_string(a) + " " + std::to_string(b);
    }
    if (op == "id") {
        switch (td::DialogId(static_cast<td::int64>(std::stoll(f.at(1)))).get_type()) {
            case td::DialogType::User: return "user";
            case td::DialogType::Chat: return "group";
            case td::DialogType::Channel: return "channel";
            case td::DialogType::SecretChat: return "secret";
            case td::DialogType::None: return "none";
        }
    }
    if (op == "user_link") {
        return std::to_string(td::LinkManager::get_link_user_id(decode(f.at(1))).get());
    }
    if (op == "entity") {
        auto text = decode(f.at(1));
        auto result = f.at(2) == "html" ? td::parse_html(text) : td::parse_markdown_v2(text);
        if (result.is_error()) return "rejected";
        const auto &entities = result.ok();
        if (entities.size() != 1) return "entity-count " + std::to_string(entities.size());
        const auto &e = entities.front();
        auto prefix = hex(text) + " " + std::to_string(e.offset) + " " + std::to_string(e.length);
        using Type = td::MessageEntity::Type;
        if (f.at(3) == "date" && e.type == Type::FormattedDate) {
            auto expected = td::FormattedDate::get_formatted_date(
                static_cast<td::int32>(std::stoi(f.at(4))), f.at(5));
            return prefix + (expected.is_ok() && e.date == expected.ok() ? " date-ok" : " date-mismatch");
        }
        if (f.at(3) == "emoji" && e.type == Type::CustomEmoji)
            return prefix + " emoji " + std::to_string(e.custom_emoji_id.get());
        return prefix + " unexpected-kind";
    }
    if (op == "bot_command") {
        auto json = decode(f.at(1));
        auto value = td::json_decode(td::MutableSlice(json.data(), json.size()));
        if (value.is_error()) return "rejected-json";
        auto command = Client::get_bot_command(value.move_as_ok());
        if (command.is_error()) return "rejected-command";
        const auto &c = *command.ok();
        return hex(c.command_) + " " + hex(c.description_) + " " + (c.is_ephemeral_ ? "1" : "0");
    }
    if (op == "bench_utf16") {
        auto text = decode(f.at(1));
        const auto repetitions = std::stoull(f.at(2));
        std::vector<size_t> endpoints;
        for (auto &s : split(f.at(3), ',')) endpoints.push_back(std::stoull(s));
        uint64_t checksum = 0;
        auto started = std::chrono::steady_clock::now();
        for (uint64_t i = 0; i < repetitions; ++i)
            for (auto offset : endpoints) checksum += td::utf8_utf16_truncate(text, offset).size();
        auto ns = std::chrono::duration_cast<std::chrono::nanoseconds>(
            std::chrono::steady_clock::now() - started).count();
        return std::to_string(ns) + " " + std::to_string(checksum);
    }
    throw std::runtime_error("unknown corpus operation");
}

int main() {
    try {
        std::string line;
        while (std::getline(std::cin, line)) std::cout << execute(split(line, '\t')) << '\n';
    } catch (const std::exception &e) {
        std::cerr << e.what() << '\n';
        return 2;
    }
}
