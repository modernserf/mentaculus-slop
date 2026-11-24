//! The harness reference face: the public-domain 8×8 monospace cell
//! (`font8x8` lineage, Marcel Sondaar / IBM VGA; Daniel Hepper packaging),
//! regenerated into the ADR-0056 face shape. Generated data — the
//! authoritative form of this table is the checked-in original; regenerate
//! with the one-shot converter, do not hand-edit.

use super::{Face, Glyph};

pub static HARNESS: Face = Face {
    name: "harness",
    ascent: 7,
    descent: 1,
    line_gap: 0,
    x_height: 5,
    cap_height: 7,
    blank_advance: 8,
    glyphs: &[
        (
            ' ',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            },
        ), //
        (
            '!',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x18, 0x3C, 0x3C, 0x18, 0x18, 0x00, 0x18, 0x00],
            },
        ), // !
        (
            '"',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x36, 0x36, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            },
        ), // "
        (
            '#',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x36, 0x36, 0x7F, 0x36, 0x7F, 0x36, 0x36, 0x00],
            },
        ), // #
        (
            '$',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0C, 0x3E, 0x03, 0x1E, 0x30, 0x1F, 0x0C, 0x00],
            },
        ), // $
        (
            '%',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x63, 0x33, 0x18, 0x0C, 0x66, 0x63, 0x00],
            },
        ), // %
        (
            '&',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1C, 0x36, 0x1C, 0x6E, 0x3B, 0x33, 0x6E, 0x00],
            },
        ), // &
        (
            '\'',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x06, 0x06, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00],
            },
        ), // '
        (
            '(',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x18, 0x0C, 0x06, 0x06, 0x06, 0x0C, 0x18, 0x00],
            },
        ), // (
        (
            ')',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x06, 0x0C, 0x18, 0x18, 0x18, 0x0C, 0x06, 0x00],
            },
        ), // )
        (
            '*',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x66, 0x3C, 0xFF, 0x3C, 0x66, 0x00, 0x00],
            },
        ), // *
        (
            '+',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x0C, 0x0C, 0x3F, 0x0C, 0x0C, 0x00, 0x00],
            },
        ), // +
        (
            ',',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C, 0x06],
            },
        ), // ,
        (
            '-',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x00, 0x3F, 0x00, 0x00, 0x00, 0x00],
            },
        ), // -
        (
            '.',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C, 0x00],
            },
        ), // .
        (
            '/',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x60, 0x30, 0x18, 0x0C, 0x06, 0x03, 0x01, 0x00],
            },
        ), // /
        (
            '0',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3E, 0x63, 0x73, 0x7B, 0x6F, 0x67, 0x3E, 0x00],
            },
        ), // 0
        (
            '1',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0C, 0x0E, 0x0C, 0x0C, 0x0C, 0x0C, 0x3F, 0x00],
            },
        ), // 1
        (
            '2',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x30, 0x1C, 0x06, 0x33, 0x3F, 0x00],
            },
        ), // 2
        (
            '3',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x30, 0x1C, 0x30, 0x33, 0x1E, 0x00],
            },
        ), // 3
        (
            '4',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x38, 0x3C, 0x36, 0x33, 0x7F, 0x30, 0x78, 0x00],
            },
        ), // 4
        (
            '5',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3F, 0x03, 0x1F, 0x30, 0x30, 0x33, 0x1E, 0x00],
            },
        ), // 5
        (
            '6',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1C, 0x06, 0x03, 0x1F, 0x33, 0x33, 0x1E, 0x00],
            },
        ), // 6
        (
            '7',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3F, 0x33, 0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x00],
            },
        ), // 7
        (
            '8',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x33, 0x1E, 0x33, 0x33, 0x1E, 0x00],
            },
        ), // 8
        (
            '9',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x33, 0x3E, 0x30, 0x18, 0x0E, 0x00],
            },
        ), // 9
        (
            ':',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x0C, 0x0C, 0x00, 0x00, 0x0C, 0x0C, 0x00],
            },
        ), // :
        (
            ';',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x0C, 0x0C, 0x00, 0x00, 0x0C, 0x0C, 0x06],
            },
        ), // ;
        (
            '<',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x18, 0x0C, 0x06, 0x03, 0x06, 0x0C, 0x18, 0x00],
            },
        ), // <
        (
            '=',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x3F, 0x00, 0x00, 0x3F, 0x00, 0x00],
            },
        ), // =
        (
            '>',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x06, 0x0C, 0x18, 0x30, 0x18, 0x0C, 0x06, 0x00],
            },
        ), // >
        (
            '?',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x30, 0x18, 0x0C, 0x00, 0x0C, 0x00],
            },
        ), // ?
        (
            '@',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3E, 0x63, 0x7B, 0x7B, 0x7B, 0x03, 0x1E, 0x00],
            },
        ), // @
        (
            'A',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0C, 0x1E, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x00],
            },
        ), // A
        (
            'B',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3F, 0x66, 0x66, 0x3E, 0x66, 0x66, 0x3F, 0x00],
            },
        ), // B
        (
            'C',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3C, 0x66, 0x03, 0x03, 0x03, 0x66, 0x3C, 0x00],
            },
        ), // C
        (
            'D',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1F, 0x36, 0x66, 0x66, 0x66, 0x36, 0x1F, 0x00],
            },
        ), // D
        (
            'E',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x7F, 0x46, 0x16, 0x1E, 0x16, 0x46, 0x7F, 0x00],
            },
        ), // E
        (
            'F',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x7F, 0x46, 0x16, 0x1E, 0x16, 0x06, 0x0F, 0x00],
            },
        ), // F
        (
            'G',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3C, 0x66, 0x03, 0x03, 0x73, 0x66, 0x7C, 0x00],
            },
        ), // G
        (
            'H',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x33, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x33, 0x00],
            },
        ), // H
        (
            'I',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00],
            },
        ), // I
        (
            'J',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x78, 0x30, 0x30, 0x30, 0x33, 0x33, 0x1E, 0x00],
            },
        ), // J
        (
            'K',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x67, 0x66, 0x36, 0x1E, 0x36, 0x66, 0x67, 0x00],
            },
        ), // K
        (
            'L',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0F, 0x06, 0x06, 0x06, 0x46, 0x66, 0x7F, 0x00],
            },
        ), // L
        (
            'M',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x63, 0x77, 0x7F, 0x7F, 0x6B, 0x63, 0x63, 0x00],
            },
        ), // M
        (
            'N',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x63, 0x67, 0x6F, 0x7B, 0x73, 0x63, 0x63, 0x00],
            },
        ), // N
        (
            'O',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1C, 0x36, 0x63, 0x63, 0x63, 0x36, 0x1C, 0x00],
            },
        ), // O
        (
            'P',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3F, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x0F, 0x00],
            },
        ), // P
        (
            'Q',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x33, 0x33, 0x3B, 0x1E, 0x38, 0x00],
            },
        ), // Q
        (
            'R',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3F, 0x66, 0x66, 0x3E, 0x36, 0x66, 0x67, 0x00],
            },
        ), // R
        (
            'S',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x33, 0x07, 0x0E, 0x38, 0x33, 0x1E, 0x00],
            },
        ), // S
        (
            'T',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x3F, 0x2D, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00],
            },
        ), // T
        (
            'U',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x3F, 0x00],
            },
        ), // U
        (
            'V',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x33, 0x33, 0x33, 0x33, 0x33, 0x1E, 0x0C, 0x00],
            },
        ), // V
        (
            'W',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
            },
        ), // W
        (
            'X',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x63, 0x63, 0x36, 0x1C, 0x1C, 0x36, 0x63, 0x00],
            },
        ), // X
        (
            'Y',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x33, 0x33, 0x33, 0x1E, 0x0C, 0x0C, 0x1E, 0x00],
            },
        ), // Y
        (
            'Z',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x7F, 0x63, 0x31, 0x18, 0x4C, 0x66, 0x7F, 0x00],
            },
        ), // Z
        (
            '[',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x06, 0x06, 0x06, 0x06, 0x06, 0x1E, 0x00],
            },
        ), // [
        (
            '\\',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x03, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x40, 0x00],
            },
        ), // \
        (
            ']',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x1E, 0x00],
            },
        ), // ]
        (
            '^',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x08, 0x1C, 0x36, 0x63, 0x00, 0x00, 0x00, 0x00],
            },
        ), // ^
        (
            '_',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF],
            },
        ), // _
        (
            '`',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0C, 0x0C, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00],
            },
        ), // `
        (
            'a',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x1E, 0x30, 0x3E, 0x33, 0x6E, 0x00],
            },
        ), // a
        (
            'b',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x07, 0x06, 0x06, 0x3E, 0x66, 0x66, 0x3B, 0x00],
            },
        ), // b
        (
            'c',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x1E, 0x33, 0x03, 0x33, 0x1E, 0x00],
            },
        ), // c
        (
            'd',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x38, 0x30, 0x30, 0x3E, 0x33, 0x33, 0x6E, 0x00],
            },
        ), // d
        (
            'e',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x1E, 0x33, 0x3F, 0x03, 0x1E, 0x00],
            },
        ), // e
        (
            'f',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x1C, 0x36, 0x06, 0x0F, 0x06, 0x06, 0x0F, 0x00],
            },
        ), // f
        (
            'g',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x6E, 0x33, 0x33, 0x3E, 0x30, 0x1F],
            },
        ), // g
        (
            'h',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x07, 0x06, 0x36, 0x6E, 0x66, 0x66, 0x67, 0x00],
            },
        ), // h
        (
            'i',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0C, 0x00, 0x0E, 0x0C, 0x0C, 0x0C, 0x1E, 0x00],
            },
        ), // i
        (
            'j',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x30, 0x00, 0x30, 0x30, 0x30, 0x33, 0x33, 0x1E],
            },
        ), // j
        (
            'k',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x07, 0x06, 0x66, 0x36, 0x1E, 0x36, 0x67, 0x00],
            },
        ), // k
        (
            'l',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x0E, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00],
            },
        ), // l
        (
            'm',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x33, 0x7F, 0x7F, 0x6B, 0x63, 0x00],
            },
        ), // m
        (
            'n',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x1F, 0x33, 0x33, 0x33, 0x33, 0x00],
            },
        ), // n
        (
            'o',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x1E, 0x33, 0x33, 0x33, 0x1E, 0x00],
            },
        ), // o
        (
            'p',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x3B, 0x66, 0x66, 0x3E, 0x06, 0x0F],
            },
        ), // p
        (
            'q',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x6E, 0x33, 0x33, 0x3E, 0x30, 0x78],
            },
        ), // q
        (
            'r',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x3B, 0x6E, 0x66, 0x06, 0x0F, 0x00],
            },
        ), // r
        (
            's',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x3E, 0x03, 0x1E, 0x30, 0x1F, 0x00],
            },
        ), // s
        (
            't',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x08, 0x0C, 0x3E, 0x0C, 0x0C, 0x2C, 0x18, 0x00],
            },
        ), // t
        (
            'u',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x33, 0x33, 0x33, 0x33, 0x6E, 0x00],
            },
        ), // u
        (
            'v',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x33, 0x33, 0x33, 0x1E, 0x0C, 0x00],
            },
        ), // v
        (
            'w',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x63, 0x6B, 0x7F, 0x7F, 0x36, 0x00],
            },
        ), // w
        (
            'x',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x63, 0x36, 0x1C, 0x36, 0x63, 0x00],
            },
        ), // x
        (
            'y',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x33, 0x33, 0x33, 0x3E, 0x30, 0x1F],
            },
        ), // y
        (
            'z',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x00, 0x00, 0x3F, 0x19, 0x0C, 0x26, 0x3F, 0x00],
            },
        ), // z
        (
            '{',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x38, 0x0C, 0x0C, 0x07, 0x0C, 0x0C, 0x38, 0x00],
            },
        ), // {
        (
            '|',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x18, 0x18, 0x18, 0x00, 0x18, 0x18, 0x18, 0x00],
            },
        ), // |
        (
            '}',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x07, 0x0C, 0x0C, 0x38, 0x0C, 0x0C, 0x07, 0x00],
            },
        ), // }
        (
            '~',
            Glyph {
                advance: 8,
                x: 0,
                y: 7,
                width: 8,
                height: 8,
                rows: &[0x6E, 0x3B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            },
        ), // ~
    ],
};
