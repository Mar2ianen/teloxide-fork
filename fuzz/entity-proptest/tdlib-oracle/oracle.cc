#include "td/telegram/MessageEntity.h"

#include <iostream>
#include <iterator>
#include <string_view>

int main(int argc, char **argv) {
    int arg = 1;
    const bool framed = arg < argc && std::string_view(argv[arg]) == "--framed";
    if (framed) {
        ++arg;
    }
    const bool html = arg < argc && std::string_view(argv[arg]) == "html";
    if (html) {
        ++arg;
    }
    if (arg != argc) {
        std::cerr << "usage: render-oracle [--framed] [html]\n";
        return 2;
    }
    td::string text;
    if (framed) {
        text.assign(std::istreambuf_iterator<char>(std::cin), {});
    } else if (!std::getline(std::cin, text)) {
        return 2;
    }
    auto parsed = html ? td::parse_html(text) : td::parse_markdown_v2(text);
    if (parsed.is_error()) {
        std::cerr << parsed.error().message().str() << '\n';
        return 1;
    }
    if (framed) {
        // Keep the first output line unambiguous when visible text contains newlines.
        constexpr std::string_view hex = "0123456789abcdef";
        for (const unsigned char byte : text) {
            std::cout << hex[byte >> 4] << hex[byte & 15];
        }
    } else {
        std::cout << text;
    }
    std::cout << '\n';
    for (const auto& e : parsed.ok()) {
        using Type = td::MessageEntity::Type;
        const auto kind = [&] {
            switch (e.type) {
                case Type::Italic: return "italic";
                case Type::Underline: return "underline";
                case Type::Bold: return "bold";
                case Type::CustomEmoji: return "custom_emoji";
                case Type::TextUrl: return "text_link";
                case Type::Strikethrough: return "strikethrough";
                case Type::Spoiler: return "spoiler";
                case Type::Code: return "code";
                case Type::Pre:
                case Type::PreCode: return "pre";
                default: return "other";
            }
        }();
        std::cout << kind << ' ' << e.offset << ' ' << e.length;
        if (e.type == Type::CustomEmoji) {
            std::cout << ' ' << e.custom_emoji_id.get();
        }
        if (e.type == Type::TextUrl || e.type == Type::PreCode) {
            std::cout << ' ' << e.argument;
        }
        std::cout << '\n';
    }
}
