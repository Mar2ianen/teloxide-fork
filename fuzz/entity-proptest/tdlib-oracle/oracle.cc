#include "td/telegram/MessageEntity.h"
#include "primitives.h"

#include <array>
#include <cstdint>
#include <iostream>
#include <iterator>
#include <sstream>
#include <string_view>
#include <vector>

namespace {

constexpr uint32_t max_request = 64 * 1024;
constexpr uint32_t max_response = 1024 * 1024;

void write_parsed(std::ostream& out, const td::string& text, const std::vector<td::MessageEntity>& entities,
                  bool framed) {
    if (framed) {
        // Keep the first output line unambiguous when visible text contains newlines.
        constexpr std::string_view hex = "0123456789abcdef";
        for (const unsigned char byte : text) {
            out << hex[byte >> 4] << hex[byte & 15];
        }
    } else {
        out << text;
    }
    out << '\n';
    for (const auto& e : entities) {
        using Type = td::MessageEntity::Type;
        const auto kind = [&] {
            switch (e.type) {
                case Type::Italic: return "italic";
                case Type::Underline: return "underline";
                case Type::Bold: return "bold";
                case Type::CustomEmoji: return "custom_emoji";
                case Type::MentionName: return "text_mention";
                case Type::FormattedDate: return "date_time";
                case Type::TextUrl: return "text_link";
                case Type::BlockQuote: return "blockquote";
                case Type::ExpandableBlockQuote: return "expandable_blockquote";
                case Type::Strikethrough: return "strikethrough";
                case Type::Spoiler: return "spoiler";
                case Type::Code: return "code";
                case Type::Pre:
                case Type::PreCode: return "pre";
                default: return "other";
            }
        }();
        out << kind << ' ' << e.offset << ' ' << e.length;
        if (e.type == Type::CustomEmoji) {
            out << ' ' << e.custom_emoji_id.get();
        }
        if (e.type == Type::MentionName) out << ' ' << e.user_id.get();
        if (e.type == Type::FormattedDate) out << ' ' << e.date.get_date() << ' ' << date_flags(e.date);
        if (e.type == Type::TextUrl || e.type == Type::PreCode) {
            out << ' ' << e.argument;
        }
        out << '\n';
    }
}

std::array<char, 4> encode_size(uint32_t size) {
    return {static_cast<char>(size >> 24), static_cast<char>(size >> 16),
            static_cast<char>(size >> 8), static_cast<char>(size)};
}

uint32_t decode_size(const std::array<char, 4>& bytes) {
    uint32_t size = 0;
    for (const unsigned char byte : bytes) {
        size = (size << 8) | byte;
    }
    return size;
}

auto parse(td::string& text, bool html) {
    return html ? td::parse_html(text) : td::parse_markdown_v2(text);
}

int batch(bool html, bool primitives) {
    // Request: u32be length + raw markup. Response: status byte (0=parsed,
    // 1=rejected) + u32be length + legacy framed success body or TDLib error.
    // Malformed/truncated infrastructure frames terminate the worker.
    for (;;) {
        std::array<char, 4> header;
        std::cin.read(header.data(), header.size());
        if (!std::cin) {
            if (std::cin.eof() && std::cin.gcount() == 0) {
                return 0;
            }
            std::cerr << "truncated batch request header\n";
            return 2;
        }
        const auto size = decode_size(header);
        if (size > max_request) {
            std::cerr << "oversized batch request\n";
            return 2;
        }
        td::string text(size, '\0');
        if (!std::cin.read(text.data(), text.size())) {
            std::cerr << "truncated batch request body\n";
            return 2;
        }
        int status = 0;
        std::string payload;
        if (primitives) {
            auto reply = primitive_request(text);
            status = reply.first;
            payload = std::move(reply.second);
        } else {
            auto parsed = parse(text, html);
            std::ostringstream body;
            if (parsed.is_error()) {
                status = 1;
                body << parsed.error().message().str();
            } else {
                write_parsed(body, text, parsed.ok(), true);
            }
            payload = std::move(body).str();
        }
        if (payload.size() > max_response) {
            std::cerr << "oversized batch result\n";
            return 2;
        }
        header = encode_size(static_cast<uint32_t>(payload.size()));
        std::cout.put(static_cast<char>(status));
        std::cout.write(header.data(), header.size());
        std::cout.write(payload.data(), payload.size());
        if (!std::cout.flush()) {
            return 2;
        }
    }
}

}  // namespace

int main(int argc, char **argv) {
    int arg = 1;
    const auto at = [&](std::string_view flag) { return arg < argc && std::string_view(argv[arg]) == flag; };
    const bool batching = at("--batch");
    const bool framed = at("--framed");
    if (framed || batching) {
        ++arg;
    }
    const bool primitives = at("primitives");
    if (primitives) ++arg;
    const bool html = at("html");
    if (html) {
        ++arg;
    }
    if (arg != argc || (primitives && (!batching || html))) {
        std::cerr << "usage: render-oracle [--batch | --framed] [html | primitives]\n";
        return 2;
    }
    if (batching) {
        return batch(html, primitives);
    }

    td::string text;
    if (framed) {
        text.assign(std::istreambuf_iterator<char>(std::cin), {});
    } else if (!std::getline(std::cin, text)) {
        return 2;
    }
    auto parsed = parse(text, html);
    if (parsed.is_error()) {
        std::cerr << parsed.error().message().str() << '\n';
        return 1;
    }
    write_parsed(std::cout, text, parsed.ok(), framed);
}
