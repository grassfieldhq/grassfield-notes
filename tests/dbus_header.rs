//! A D-Bus message may carry header fields and flags that a program does not know: the specification
//! asks for them to be ignored. One such message must not end the connection to screen readers
//! (vendor/zbus/BACKPORT.md).
#![cfg(target_os = "linux")]

use zbus::message::{Flags, Message};
use zbus::zvariant::serialized::{Context, Data};
use zbus::zvariant::LE;

/// A signal `M` of `a.b` from `/`, as received, with the flags `flags` and `last` as the bytes of the
/// last field of its header.
fn received(flags: u8, last: &[u8]) -> zbus::Result<Message> {
    let mut fields = vec![1, 1, b'o', 0, 1, 0, 0, 0, b'/', 0, 0, 0, 0, 0, 0, 0];
    fields.extend([2, 1, b's', 0, 3, 0, 0, 0, b'a', b'.', b'b', 0, 0, 0, 0, 0]);
    fields.extend([3, 1, b's', 0, 1, 0, 0, 0, b'M', 0]);
    if !last.is_empty() {
        // (a field starts on 8 bytes; the length does not count what follows the last one)
        fields.resize(fields.len().next_multiple_of(8), 0);
        fields.extend(last);
    }
    let mut bytes = vec![b'l', 4, flags, 1, 0, 0, 0, 0, 7, 0, 0, 0];
    bytes.extend(u32::try_from(fields.len()).unwrap().to_le_bytes());
    bytes.extend(fields);
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    // SAFETY: the bytes are a message without file descriptors
    unsafe { Message::from_bytes(Data::new(bytes, Context::new_dbus(LE, 0))) }
}

fn is_the_signal(message: &Message) {
    let header = message.header();
    assert_eq!(header.path().unwrap().as_str(), "/");
    assert_eq!(header.interface().unwrap().as_str(), "a.b");
    assert_eq!(header.member().unwrap().as_str(), "M");
}

#[test]
fn an_unknown_header_field_is_ignored() {
    is_the_signal(&received(0, &[]).unwrap());
    // a string, a number, and an array of structures
    for last in [
        &[10, 1, b's', 0, 1, 0, 0, 0, b'x', 0][..],
        &[200, 1, b'u', 0, 9, 0, 0, 0],
        &[255, 4, b'a', b'(', b'u', b')', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        is_the_signal(&received(0, last).unwrap());
    }
}

#[test]
fn an_unknown_flag_is_ignored() {
    let message = received(0x81, &[]).unwrap();
    is_the_signal(&message);
    assert_eq!(message.primary_header().flags(), Flags::NoReplyExpected);
}

#[test]
fn the_field_zero_is_still_an_error() {
    assert!(received(0, &[0, 1, b'u', 0, 9, 0, 0, 0]).is_err());
    // and so is a field cut short
    assert!(received(0, &[10, 1, b's', 0, 9, 0, 0, 0, b'x', 0]).is_err());
}
