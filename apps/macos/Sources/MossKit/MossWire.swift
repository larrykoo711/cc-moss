import Foundation

/// Canonical JSON decoding gateway shared across MossKit and CCMoss so callers
/// never instantiate ad-hoc `JSONDecoder` copies or repeat UTF-8 boilerplate.
public enum MossWire {
    /// Returns a configured `JSONDecoder` (fresh per call for Sendable/thread safety).
    public static func makeDecoder(snakeCase: Bool = false) -> JSONDecoder {
        let decoder = JSONDecoder()
        if snakeCase {
            decoder.keyDecodingStrategy = .convertFromSnakeCase
        }
        return decoder
    }

    /// Decode a `Decodable` wire payload from raw `Data`.
    public static func decode<T: Decodable>(
        _ type: T.Type,
        from data: Data,
        snakeCase: Bool = false
    ) throws -> T {
        try makeDecoder(snakeCase: snakeCase).decode(type, from: data)
    }

    /// Decode a `Decodable` wire payload from a UTF-8 `String`.
    public static func decode<T: Decodable>(
        _ type: T.Type,
        fromUtf8 string: String,
        snakeCase: Bool = false
    ) throws -> T {
        try decode(type, from: Data(string.utf8), snakeCase: snakeCase)
    }

    /// Decode a `Decodable` wire payload from `Data`, returning `nil` on decode failure.
    public static func decodeIfPresent<T: Decodable>(
        _ type: T.Type,
        from data: Data,
        snakeCase: Bool = false
    ) -> T? {
        try? decode(type, from: data, snakeCase: snakeCase)
    }

    /// Decode a `Decodable` wire payload from a UTF-8 `String`, returning `nil` on decode failure.
    public static func decodeIfPresent<T: Decodable>(
        _ type: T.Type,
        fromUtf8 string: String,
        snakeCase: Bool = false
    ) -> T? {
        try? decode(type, fromUtf8: string, snakeCase: snakeCase)
    }
}
