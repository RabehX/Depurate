// SPDX-License-Identifier: GPL-3.0-or-later
//! The small programs that run inside the kernel. They are written instruction by instruction, so
//! building the project needs no BPF compiler.

use super::{OriginalTarget, PortKey};

const LOOKUP: i32 = 1;
const UPDATE: i32 = 2;
const DELETE: i32 = 3;
const GET_UID: i32 = 15;
const GET_SOCKET_COOKIE: i32 = 46;

// Where the kernel puts the fields of `bpf_sock_addr` ...
const USER_IP4: i16 = 4;
const USER_IP6: [i16; 4] = [8, 12, 16, 20];
const USER_PORT: i16 = 24;
const PROTOCOL: i16 = 36;
// ... and of `bpf_sock_ops`.
const OP: i16 = 0;
const FAMILY: i16 = 20;
/// The only port here that is not in network byte order.
const LOCAL_PORT: i16 = 68;
const CONNECTED: i32 = 4;

/// Registers: 0 holds results, 1 to 5 arguments, 6 to 9 survive calls, and 10 is the end of the stack.
const R0: u8 = 0;
const R1: u8 = 1;
const R2: u8 = 2;
const R3: u8 = 3;
const R4: u8 = 4;
const R6: u8 = 6;
const R7: u8 = 7;
const STACK: u8 = 10;

pub const OP_LD_IMM64: u8 = 0x18;
pub const OP_LDX_MEM_W: u8 = 0x61;
pub const OP_LDX_MEM_DW: u8 = 0x79;
pub const OP_STX_MEM_W: u8 = 0x63;
pub const OP_STX_MEM_DW: u8 = 0x7b;
pub const OP_ADD64_IMM: u8 = 0x07;
pub const OP_MOV32_IMM: u8 = 0xb4;
pub const OP_MOV64_IMM: u8 = 0xb7;
pub const OP_MOV64_REG: u8 = 0xbf;
pub const OP_JA: u8 = 0x05;
pub const OP_JEQ_IMM: u8 = 0x15;
pub const OP_JNE_IMM: u8 = 0x55;
pub const OP_JNE_REG: u8 = 0x5d;
pub const OP_CALL: u8 = 0x85;
pub const OP_EXIT: u8 = 0x95;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BpfInsn {
    pub code: u8,
    /// The target register in the low half, the source register in the high half.
    pub regs: u8,
    pub off: i16,
    pub imm: i32,
}

type Label = usize;

#[derive(Default)]
struct Assembler {
    code: Vec<BpfInsn>,
    labels: Vec<usize>,
    jumps: Vec<(usize, Label)>,
}

impl Assembler {
    fn label(&mut self) -> Label {
        self.labels.push(usize::MAX);
        self.labels.len() - 1
    }

    /// Makes jumps to `label` arrive here.
    fn place(&mut self, label: Label) {
        self.labels[label] = self.code.len();
    }

    fn emit(&mut self, code: u8, to: u8, from: u8, off: i16, imm: i32) {
        self.code.push(BpfInsn { code, regs: to | from << 4, off, imm });
    }

    fn jump(&mut self, code: u8, a: u8, b: u8, imm: i32, label: Label) {
        self.jumps.push((self.code.len(), label));
        self.emit(code, a, b, 0, imm);
    }

    fn goto(&mut self, label: Label) {
        self.jump(OP_JA, 0, 0, 0, label);
    }

    fn if_eq(&mut self, register: u8, value: i32, label: Label) {
        self.jump(OP_JEQ_IMM, register, 0, value, label);
    }

    fn if_ne(&mut self, register: u8, value: i32, label: Label) {
        self.jump(OP_JNE_IMM, register, 0, value, label);
    }

    fn load(&mut self, to: u8, from: u8, off: i16) {
        self.emit(OP_LDX_MEM_W, to, from, off, 0);
    }

    fn store(&mut self, to: u8, from: u8, off: i16) {
        self.emit(OP_STX_MEM_W, to, from, off, 0);
    }

    fn store64(&mut self, to: u8, from: u8, off: i16) {
        self.emit(OP_STX_MEM_DW, to, from, off, 0);
    }

    fn set32(&mut self, register: u8, value: i32) {
        self.emit(OP_MOV32_IMM, register, 0, 0, value);
    }

    fn set(&mut self, register: u8, value: i32) {
        self.emit(OP_MOV64_IMM, register, 0, 0, value);
    }

    fn copy(&mut self, to: u8, from: u8) {
        self.emit(OP_MOV64_REG, to, from, 0, 0);
    }

    fn point_to_stack(&mut self, register: u8, off: i32) {
        self.copy(register, STACK);
        self.emit(OP_ADD64_IMM, register, 0, 0, off);
    }

    fn call(&mut self, function: i32) {
        self.emit(OP_CALL, 0, 0, 0, function);
    }

    /// Looks up or deletes the entry whose key is on the stack.
    fn call_map(&mut self, function: i32, map: i32, key: i32) {
        self.emit(OP_LD_IMM64, R1, 1, 0, map);
        self.emit(0, 0, 0, 0, 0);
        self.point_to_stack(R2, key);
        if function != UPDATE {
            self.call(function);
        }
    }

    /// Stores an entry. Both its key and its value are on the stack.
    fn update_map(&mut self, map: i32, key: i32, value: i32) {
        self.call_map(UPDATE, map, key);
        self.point_to_stack(R3, value);
        self.set(R4, 0);
        self.call(UPDATE);
    }

    /// Goes to `allow` unless the current app is one of the filtered ones.
    fn allow_other_apps(&mut self, uid_map: i32, allow: Label) {
        self.call(GET_UID);
        self.store(STACK, R0, -4);
        self.call_map(LOOKUP, uid_map, -4);
        self.if_eq(R0, 0, allow);
    }

    /// The start of both connect programs. QUIC is refused, which makes the apps use TCP instead.
    fn check_connection(&mut self, uid_map: i32, allow: Label, deny: Label) {
        self.copy(R6, R1);
        self.load(R1, R6, USER_PORT);
        self.if_ne(R1, network_order(443), allow);
        self.allow_other_apps(uid_map, allow);
        self.load(R1, R6, PROTOCOL);
        self.if_eq(R1, libc::IPPROTO_UDP, deny);
        self.if_ne(R1, libc::IPPROTO_TCP, allow);
    }

    /// Stores the socket's cookie on the stack at -8, and the start of an `OriginalTarget` at -32.
    fn begin_target(&mut self, family: i32) {
        self.copy(R1, R6);
        self.call(GET_SOCKET_COOKIE);
        self.store64(STACK, R0, -8);
        self.set32(R1, family);
        self.store(STACK, R1, -32);
        self.load(R1, R6, USER_PORT);
        self.store(STACK, R1, -28);
    }

    fn return_value(&mut self, value: i32) {
        self.set(R0, value);
        self.emit(OP_EXIT, 0, 0, 0, 0);
    }

    fn finish(mut self) -> Vec<BpfInsn> {
        for (from, label) in self.jumps {
            self.code[from].off = (self.labels[label] - from - 1) as i16;
        }
        self.code
    }
}

fn network_order(port: u16) -> i32 {
    port.to_be().into()
}

/// Four address bytes, as the kernel's programs see them.
fn address(bytes: [u8; 4]) -> i32 {
    i32::from_ne_bytes(bytes)
}

const LOCALHOST: [u8; 4] = [127, 0, 0, 1];
const LOCALHOST_6_END: [u8; 4] = [0, 0, 0, 1];
/// The third part of an IPv4 address inside an IPv6 address.
const MAPPED_IP4: [u8; 4] = [0, 0, 0xff, 0xff];

/// For new IPv4 connections: sends HTTPS to the proxy. With `cookie_map`, it also notes where each
/// connection was going.
pub fn build_connect4_prog(uid_map: i32, cookie_map: Option<i32>, proxy_port: u16) -> Vec<BpfInsn> {
    let mut a = Assembler::default();
    let (allow, deny) = (a.label(), a.label());
    a.check_connection(uid_map, allow, deny);
    a.load(R7, R6, USER_IP4);
    a.if_eq(R7, address(LOCALHOST), allow);

    if let Some(cookie_map) = cookie_map {
        a.begin_target(libc::AF_INET);
        a.store(STACK, R7, -24);
        a.set(R1, 0);
        a.store(STACK, R1, -20);
        a.store64(STACK, R1, -16);
        a.update_map(cookie_map, -8, -32);
    }

    // Linux 5.10 only allows writing these fields from a register.
    a.set32(R1, address(LOCALHOST));
    a.store(R6, R1, USER_IP4);
    a.set32(R1, network_order(proxy_port));
    a.store(R6, R1, USER_PORT);

    a.place(allow);
    a.return_value(1);
    a.place(deny);
    a.return_value(0);
    a.finish()
}

/// The same for IPv6. Without `redirect`, IPv6 is refused and the apps use IPv4 instead.
pub fn build_connect6_prog(uid_map: i32, cookie_map: Option<i32>, proxy_port: u16, redirect: bool) -> Vec<BpfInsn> {
    let mut a = Assembler::default();
    let (allow, deny, maybe_mapped, is_remote) = (a.label(), a.label(), a.label(), a.label());
    a.check_connection(uid_map, allow, deny);

    // Leaves ::1 and ::ffff:127.0.0.1 alone.
    a.load(R1, R6, USER_IP6[0]);
    a.if_ne(R1, 0, is_remote);
    a.load(R1, R6, USER_IP6[1]);
    a.if_ne(R1, 0, is_remote);
    a.load(R1, R6, USER_IP6[2]);
    a.if_ne(R1, 0, maybe_mapped);
    a.load(R1, R6, USER_IP6[3]);
    a.if_eq(R1, address(LOCALHOST_6_END), allow);
    a.goto(is_remote);
    a.place(maybe_mapped);
    // Comparing with a constant would extend its highest bit to 64 bits, so this compares registers.
    a.set32(R2, address(MAPPED_IP4));
    a.jump(OP_JNE_REG, R1, R2, 0, is_remote);
    a.load(R1, R6, USER_IP6[3]);
    a.if_eq(R1, address(LOCALHOST), allow);

    a.place(is_remote);
    if redirect {
        if let Some(cookie_map) = cookie_map {
            a.begin_target(libc::AF_INET6);
            for (part, stack) in USER_IP6.into_iter().zip([-24, -20, -16, -12]) {
                a.load(R1, R6, part);
                a.store(STACK, R1, stack);
            }
            a.update_map(cookie_map, -8, -32);
        }
        a.set32(R1, 0);
        USER_IP6[..3].iter().for_each(|&part| a.store(R6, R1, part));
        a.set32(R1, address(LOCALHOST_6_END));
        a.store(R6, R1, USER_IP6[3]);
        a.set32(R1, network_order(proxy_port));
        a.store(R6, R1, USER_PORT);
    } else {
        a.goto(deny);
    }

    a.place(allow);
    a.return_value(1);
    a.place(deny);
    a.return_value(0);
    a.finish()
}

/// For UDP without a connection: refuses QUIC.
pub fn build_udp_sendmsg_prog(uid_map: i32) -> Vec<BpfInsn> {
    let mut a = Assembler::default();
    let allow = a.label();
    a.load(R1, R1, USER_PORT);
    a.if_ne(R1, network_order(443), allow);
    a.allow_other_apps(uid_map, allow);
    a.return_value(0);
    a.place(allow);
    a.return_value(1);
    a.finish()
}

/// Runs once a connection is open. Only now is its local port known, by which the proxy recognizes it,
/// so this moves the noted target from `cookie_map` to `port_map`.
pub fn build_sock_ops_prog(cookie_map: i32, port_map: i32) -> Vec<BpfInsn> {
    const TARGET: i16 = -40;
    const KEY: i16 = -16;
    const { assert!(size_of::<OriginalTarget>() == 24 && size_of::<PortKey>() == 8) };

    let mut a = Assembler::default();
    let done = a.label();
    a.copy(R6, R1);
    a.load(R1, R6, OP);
    a.if_ne(R1, CONNECTED, done);

    a.copy(R1, R6);
    a.call(GET_SOCKET_COOKIE);
    a.store64(STACK, R0, -8);
    a.call_map(LOOKUP, cookie_map, -8);
    a.if_eq(R0, 0, done);

    a.copy(R7, R0);
    for part in [0, 8, 16] {
        a.emit(OP_LDX_MEM_DW, R1, R7, part, 0);
        a.store64(STACK, R1, TARGET + part);
    }
    a.load(R1, R6, FAMILY);
    a.store(STACK, R1, KEY);
    a.load(R1, R6, LOCAL_PORT);
    a.store(STACK, R1, KEY + 4);
    a.update_map(port_map, KEY.into(), TARGET.into());
    a.call_map(DELETE, cookie_map, -8);

    a.place(done);
    a.return_value(1);
    a.finish()
}
