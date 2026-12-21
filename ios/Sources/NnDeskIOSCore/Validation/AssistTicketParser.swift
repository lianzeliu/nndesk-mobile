// @author kongweiguang

import Foundation

// MARK: - 远程协助分享口令纯 Swift 预解析器

/// 协助口令与 6 位 PIN 本地智能拆填器（既可在无 FFI 依赖下独立单测，也可作为 Rust `parse_assist_input` 的前置轻量校验）。
public enum AssistTicketParser {
    /// 从整段分享口令（如微信复制的 `【nnDesk 远程协助】连接票据：nnd1:xxxx 验证码：847 291`）中拆出票据/节点 ID 与 6 位数字验证码。
    public static func parse(_ rawText: String) -> ParsedAssistTicket {
        let trimmed = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return ParsedAssistTicket(valid: false, errorMessage: nil)
        }

        // 1. 提取 `nnd1:` 分享票据 token
        let tokens = trimmed.components(separatedBy: .whitespacesAndNewlines)
        var extractedTicket: String?
        for token in tokens {
            let cleaned = token.trimmingCharacters(in: CharacterSet(charactersIn: "，。；！？、【】()[]<>\"'"))
            if let range = cleaned.range(of: "nnd1:", options: [.caseInsensitive]) {
                let candidate = String(cleaned[range.lowerBound...])
                if candidate.count > 8 {
                    extractedTicket = candidate
                    break
                }
            }
        }

        // 2. 提取 6 位 PIN（兼容 `847 291`、`847-291` 或连续 6 位 `847291`）
        let extractedPin = extractSixDigitPin(from: trimmed, ticketSubstring: extractedTicket)

        if let ticket = extractedTicket {
            return ParsedAssistTicket(
                valid: true,
                normalizedTicket: ticket,
                endpointId: nil,
                extractedPin: extractedPin
            )
        }

        // 3. 若不含 `nnd1:`，检查是否为 52~68 位十六进制 / Base32 Iroh `EndpointId`
        for token in tokens {
            let cleaned = token.trimmingCharacters(in: CharacterSet(charactersIn: "，。；！？、【】()[]<>\"'"))
            if isLikelyEndpointId(cleaned) {
                return ParsedAssistTicket(
                    valid: true,
                    normalizedTicket: cleaned,
                    endpointId: cleaned,
                    extractedPin: extractedPin
                )
            }
        }

        return ParsedAssistTicket(
            valid: false,
            extractedPin: extractedPin,
            errorMessage: "未识别到有效的 nnd1: 连接票据或电脑节点 ID"
        )
    }

    /// 将 6 位数字验证码格式化为易读的 `3+3` 分组展示（如 `"847291" -> "847 291"`），非纯数字密码原样保留。
    public static func formatPinDisplay(_ raw: String) -> String {
        let compact = raw.filter { !$0.isWhitespace && $0 != "-" }
        guard compact.count == 6, compact.allSatisfy(\.isNumber) else {
            return raw
        }
        let prefix = compact.prefix(3)
        let suffix = compact.suffix(3)
        return "\(prefix) \(suffix)"
    }

    private static func isLikelyEndpointId(_ text: String) -> Bool {
        guard (32...72).contains(text.count) else { return false }
        return text.allSatisfy { ch in
            ch.isASCII && (ch.isLetter || ch.isNumber || ch == "-" || ch == "_")
        }
    }

    private static func extractSixDigitPin(from fullText: String, ticketSubstring: String?) -> String? {
        var scrubbed = fullText
        if let ticketSubstring {
            scrubbed = scrubbed.replacingOccurrences(of: ticketSubstring, with: " ")
        }

        // 优先匹配 `123 456` 或 `123-456` 分组数字
        let groupedPattern = #"(?<![0-9])([0-9]{3})[\s\-]([0-9]{3})(?![0-9])"#
        if let regex = try? NSRegularExpression(pattern: groupedPattern),
           let match = regex.firstMatch(in: scrubbed, range: NSRange(scrubbed.startIndex..., in: scrubbed)),
           let r1 = Range(match.range(at: 1), in: scrubbed),
           let r2 = Range(match.range(at: 2), in: scrubbed)
        {
            return String(scrubbed[r1]) + String(scrubbed[r2])
        }

        // 匹配独立 6 位数字
        let plainPattern = #"(?<![0-9A-Za-z])([0-9]{6})(?![0-9A-Za-z])"#
        if let regex = try? NSRegularExpression(pattern: plainPattern),
           let match = regex.firstMatch(in: scrubbed, range: NSRange(scrubbed.startIndex..., in: scrubbed)),
           let r1 = Range(match.range(at: 1), in: scrubbed)
        {
            return String(scrubbed[r1])
        }
        return nil
    }
}
