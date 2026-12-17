//! Vanilla sunucuyla TCP bağlantısı: handshake → status / login.
//!
//! Paket kimlikleri modern (1.8+) vanilla sürümlerinde sabit olan durum
//! paketleri içindir. Canlı sunucu doğrulaması M3'te yapılacak
//! (TODO(clean-room): gerçek vanilla ile test edilecek).

use std::io;
use std::net::TcpStream;

use crate::deflate::{zlib_compress, zlib_decompress};
use crate::frame::{read_frame, write_frame, ByteReader};
use crate::status::{parse_status, StatusResponse};
use crate::varint::{write_string, write_varint};

/// Handshake: nextState değerleri.
pub const NEXT_STATUS: i32 = 1;
pub const NEXT_LOGIN: i32 = 2;

/// Login state clientbound paket id'leri.
pub const LOGIN_DISCONNECT: i32 = 0x00;
pub const LOGIN_SUCCESS: i32 = 0x02;
pub const LOGIN_SET_COMPRESSION: i32 = 0x03;

/// Login durumunda sunucudan gelen olay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginEvent {
    Success {
        uuid: [u8; 16],
        username: String,
    },
    /// Eşik >= 0 ise sonraki çerçeveler sıkıştırılır (M3: zlib).
    SetCompression(i32),
    Disconnect(String),
    /// Bilinmeyen paket — atlanabilir, M3'te genişletilecek.
    Unknown(i32),
}

/// Vanilla sunucusuna açık tek TCP bağlantısı.
pub struct Connection {
    stream: TcpStream,
    /// -1 = kapalı. `SetCompression` sonrası güncellenir.
    pub compression_threshold: i32,
}

impl Connection {
    pub fn connect(host: &str, port: u16) -> io::Result<Self> {
        let stream = TcpStream::connect((host, port))?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream,
            compression_threshold: -1,
        })
    }

    /// Paket id + gövde gönderir. Sıkıştırma eşiği aktifse çerçeve katmanı uygulanır.
    pub fn send_packet(&mut self, packet_id: i32, body: &[u8]) -> io::Result<()> {
        let mut payload = Vec::with_capacity(body.len() + 5);
        write_varint(&mut payload, packet_id);
        payload.extend_from_slice(body);
        self.write_logical_frame(&payload)
    }

    /// Bir paket okur: (id, gövde). Sıkıştırma eşiği aktifse çözülür.
    pub fn read_packet(&mut self) -> io::Result<(i32, Vec<u8>)> {
        let frame = self.read_logical_frame()?;
        let mut r = ByteReader::new(&frame);
        let id = r.varint()?;
        Ok((id, r.rest().to_vec()))
    }

    /// Sıkıştırma katmanı uygulanmış çerçeve oku.
    ///
    /// Protokol: Set Compression sonrası her çerçeve
    /// `[VeriUzunluğu VarInt][payload]` şeklindedir. Uzunluk 0 ise payload
    /// hamdir; değilse payload bir zlib akışıdır ve uzunlukla eşleşmelidir.
    fn read_logical_frame(&mut self) -> io::Result<Vec<u8>> {
        let frame = read_frame(&mut self.stream)?;
        if self.compression_threshold < 0 {
            return Ok(frame);
        }
        let mut r = ByteReader::new(&frame);
        let data_len = r.varint()?;
        let rest = r.rest();
        if data_len == 0 {
            return Ok(rest.to_vec());
        }
        let out = zlib_decompress(rest)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        if out.len() != data_len as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sıkıştırılmış veri uzunluğu uyuşmuyor",
            ));
        }
        Ok(out)
    }

    /// Sıkıştırma katmanı uygulanmış çerçeve yaz.
    ///
    /// Eşik >= 0 iken: payload uzunluğu >= eşik ise zlib sıkıştırılır,
    /// değilse uzunluk 0 önekiyle ham gönderilir.
    fn write_logical_frame(&mut self, payload: &[u8]) -> io::Result<()> {
        if self.compression_threshold < 0 {
            return write_frame(&mut self.stream, payload);
        }
        let mut frame = Vec::with_capacity(payload.len() + 8);
        if payload.len() >= self.compression_threshold as usize {
            let compressed = zlib_compress(payload);
            // Protokol: veri uzunluğu ALICIYA GİDEN (sıkıştırılmamış) boyuttur.
            write_varint(&mut frame, payload.len() as i32);
            frame.extend_from_slice(&compressed);
        } else {
            write_varint(&mut frame, 0);
            frame.extend_from_slice(payload);
        }
        write_frame(&mut self.stream, &frame)
    }

    /// Handshake paketi (id 0x00): protokol + adres + port + hedef durum.
    pub fn handshake(&mut self, protocol: i32, host: &str, port: u16, next: i32) -> io::Result<()> {
        let mut body = Vec::new();
        write_varint(&mut body, protocol);
        write_string(&mut body, host);
        body.extend_from_slice(&port.to_be_bytes());
        write_varint(&mut body, next);
        self.send_packet(0x00, &body)
    }

    /// Status state: istek gönder.
    pub fn status_request(&mut self) -> io::Result<()> {
        self.send_packet(0x00, &[])
    }

    /// Status yanıtı (JSON) al ve çöz.
    pub fn read_status_response(&mut self) -> io::Result<StatusResponse> {
        let (id, body) = self.read_packet()?;
        if id != 0x00 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("beklenmeyen status paketi id={id}"),
            ));
        }
        let mut r = ByteReader::new(&body);
        let json = r.string()?;
        parse_status(&json)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "status JSON çözümlenemedi"))
    }

    /// Latency ölçümü: nonce gönder, aynısını bekle.
    pub fn ping(&mut self, nonce: i64) -> io::Result<i64> {
        let mut body = Vec::new();
        body.extend_from_slice(&nonce.to_be_bytes());
        self.send_packet(0x01, &body)?;
        let (id, resp) = self.read_packet()?;
        if id != 0x01 || resp.len() < 8 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "beklenmeyen pong",
            ));
        }
        Ok(i64::from_be_bytes(resp[..8].try_into().unwrap()))
    }

    /// Login Start (id 0x00): kullanıcı adı + UUID.
    /// Not: offline UUID üretimi (MD5 tabanlı) M3'te eklenecek; şimdilik
    /// sunucu offline modda kendi türetir, idempotent test için verilir.
    pub fn login_start(&mut self, username: &str, uuid: [u8; 16]) -> io::Result<()> {
        let mut body = Vec::new();
        write_string(&mut body, username);
        body.extend_from_slice(&uuid);
        self.send_packet(0x00, &body)
    }

    /// Login state'den bir sonraki olayı okur.
    pub fn read_login_event(&mut self) -> io::Result<LoginEvent> {
        let (id, body) = self.read_packet()?;
        let mut r = ByteReader::new(&body);
        Ok(match id {
            LOGIN_DISCONNECT => LoginEvent::Disconnect(r.string()?),
            LOGIN_SUCCESS => {
                let mut uuid = [0u8; 16];
                uuid.copy_from_slice(r.take(16)?);
                let username = r.string()?;
                LoginEvent::Success { uuid, username }
            }
            LOGIN_SET_COMPRESSION => {
                let threshold = r.varint()?;
                self.compression_threshold = threshold;
                LoginEvent::SetCompression(threshold)
            }
            other => LoginEvent::Unknown(other),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::read_frame;
    use crate::frame::write_frame;
    use crate::varint::read_varint;
    use std::net::TcpListener;
    use std::thread;

    /// Handshake gövdesinin beklenen baytları (altın test).
    #[test]
    fn handshake_bytes_match_protocol_spec() {
        // send_packet'ın yaptığı gibi: packet id + gövde
        let mut conn_body = Vec::new();
        write_varint(&mut conn_body, 0x00);
        write_varint(&mut conn_body, 767);
        write_string(&mut conn_body, "localhost");
        conn_body.extend_from_slice(&25565u16.to_be_bytes());
        write_varint(&mut conn_body, 1);

        let mut expected = Vec::new();
        write_varint(&mut expected, 0x00); // packet id
        expected.extend_from_slice(&[
            0xFF, 0x05, // protocol 767
            0x09, b'l', b'o', b'c', b'a', b'l', b'h', b'o', b's', b't', // "localhost"
            0x63, 0xDD, // port 25565
            0x01, // next = status
        ]);
        assert_eq!(conn_body, expected, "handshake baytları protokol dokümanıyla aynı olmalı");
    }

    /// Mock vanilla sunucu: handshake + status + ping akışını doğrular.
    #[test]
    fn status_flow_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();

            // 1) Handshake
            let frame = read_frame(&mut sock).unwrap();
            let mut r = ByteReader::new(&frame);
            assert_eq!(r.varint().unwrap(), 0x00);
            assert_eq!(r.varint().unwrap(), 767);
            assert_eq!(r.string().unwrap(), "localhost");
            assert_eq!(r.u16().unwrap(), addr.port());
            assert_eq!(r.varint().unwrap(), NEXT_STATUS);

            // 2) Status isteği (boş gövde)
            let frame = read_frame(&mut sock).unwrap();
            let mut r = ByteReader::new(&frame);
            assert_eq!(r.varint().unwrap(), 0x00);
            assert_eq!(r.remaining(), 0);

            // 3) Status yanıtı
            let json = r#"{"version":{"name":"1.21.4","protocol":769},"players":{"max":20,"online":3},"description":{"text":"Mock"}} "#;
            let mut body = Vec::new();
            write_varint(&mut body, 0x00);
            write_string(&mut body, json);
            write_frame(&mut sock, &body).unwrap();

            // 4) Ping/Pong
            let frame = read_frame(&mut sock).unwrap();
            let mut r = ByteReader::new(&frame);
            assert_eq!(r.varint().unwrap(), 0x01);
            let nonce = r.i64().unwrap();
            let mut body = Vec::new();
            write_varint(&mut body, 0x01);
            body.extend_from_slice(&nonce.to_be_bytes());
            write_frame(&mut sock, &body).unwrap();
        });

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "localhost", addr.port(), NEXT_STATUS).unwrap();
        conn.status_request().unwrap();
        let status = conn.read_status_response().unwrap();
        assert_eq!(status.protocol, 769);
        assert_eq!(status.version_name, "1.21.4");
        assert_eq!(status.players_online, 3);
        assert_eq!(status.players_max, 20);

        let pong = conn.ping(123456789).unwrap();
        assert_eq!(pong, 123456789);

        server.join().unwrap();
    }

    /// Mock offline login: Login Success akışı.
    #[test]
    fn login_success_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();

            // Handshake → login
            let frame = read_frame(&mut sock).unwrap();
            let mut r = ByteReader::new(&frame);
            assert_eq!(r.varint().unwrap(), 0x00);
            let _proto = r.varint().unwrap();
            let _host = r.string().unwrap();
            let _port = r.u16().unwrap();
            assert_eq!(r.varint().unwrap(), NEXT_LOGIN);

            // Login Start: ad + UUID
            let frame = read_frame(&mut sock).unwrap();
            let mut r = ByteReader::new(&frame);
            assert_eq!(r.varint().unwrap(), 0x00);
            assert_eq!(r.string().unwrap(), "Steve");
            let uuid = r.take(16).unwrap().to_vec();
            assert_eq!(uuid, vec![7u8; 16]);

            // Login Success gönder (id 0x02): UUID + ad + 0 property
            let mut body = Vec::new();
            write_varint(&mut body, LOGIN_SUCCESS);
            body.extend_from_slice(&[7u8; 16]);
            write_string(&mut body, "Steve");
            write_varint(&mut body, 0); // property count
            write_frame(&mut sock, &body).unwrap();
        });

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "localhost", addr.port(), NEXT_LOGIN).unwrap();
        conn.login_start("Steve", [7u8; 16]).unwrap();
        match conn.read_login_event().unwrap() {
            LoginEvent::Success { uuid, username } => {
                assert_eq!(uuid, [7u8; 16]);
                assert_eq!(username, "Steve");
            }
            other => panic!("Success bekleniyordu: {other:?}"),
        }
        assert_eq!(conn.compression_threshold, -1);

        server.join().unwrap();
    }

    /// Set Compression algılanır ve eşik kaydedilir (sıkıştırma M3).
    #[test]
    fn set_compression_is_detected() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = read_frame(&mut sock).unwrap(); // handshake
            let _ = read_frame(&mut sock).unwrap(); // login start
            let mut body = Vec::new();
            write_varint(&mut body, LOGIN_SET_COMPRESSION);
            write_varint(&mut body, 256);
            write_frame(&mut sock, &body).unwrap();
        });

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "localhost", addr.port(), NEXT_LOGIN).unwrap();
        conn.login_start("Alex", [0u8; 16]).unwrap();
        match conn.read_login_event().unwrap() {
            LoginEvent::SetCompression(256) => {}
            other => panic!("SetCompression(256) bekleniyordu: {other:?}"),
        }
        assert_eq!(conn.compression_threshold, 256);

        server.join().unwrap();
    }

    /// Sunucu disconnect gönderirse mesaj alınır.
    #[test]
    fn login_disconnect_delivers_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = read_frame(&mut sock).unwrap();
            let _ = read_frame(&mut sock).unwrap();
            let mut body = Vec::new();
            write_varint(&mut body, LOGIN_DISCONNECT);
            write_string(&mut body, "Sunucu dolu");
            write_frame(&mut sock, &body).unwrap();
        });

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "localhost", addr.port(), NEXT_LOGIN).unwrap();
        conn.login_start("Alex", [0u8; 16]).unwrap();
        match conn.read_login_event().unwrap() {
            LoginEvent::Disconnect(msg) => assert_eq!(msg, "Sunucu dolu"),
            other => panic!("Disconnect bekleniyordu: {other:?}"),
        }

        server.join().unwrap();
    }

    /// Sunucu Set Compression gönderir → Success sıkıştırılmış gelir.
    #[test]
    fn compressed_login_success_roundtrip() {
        use crate::deflate::zlib_compress;
        use crate::varint::write_varint;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = read_frame(&mut sock).unwrap(); // handshake
            let _ = read_frame(&mut sock).unwrap(); // login start

            // Set Compression(16) — henüz sıkıştırılmamış gönderilir
            let mut body = Vec::new();
            write_varint(&mut body, LOGIN_SET_COMPRESSION);
            write_varint(&mut body, 16);
            write_frame(&mut sock, &body).unwrap();

            // Login Success — payload 16+ bayt → sıkıştırılmış çerçeve
            let mut payload = Vec::new();
            write_varint(&mut payload, LOGIN_SUCCESS);
            payload.extend_from_slice(&[9u8; 16]);
            write_string(&mut payload, "ZorluOyuncu");
            write_varint(&mut payload, 0);
            assert!(payload.len() >= 16, "test önkoşulu");
            let compressed = zlib_compress(&payload);
            let mut frame = Vec::new();
            write_varint(&mut frame, payload.len() as i32); // sıkıştırılmamış boyut
            frame.extend_from_slice(&compressed);
            write_frame(&mut sock, &frame).unwrap();
        });

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "127.0.0.1", addr.port(), NEXT_LOGIN).unwrap();
        conn.login_start("ZorluOyuncu", [9u8; 16]).unwrap();

        match conn.read_login_event().unwrap() {
            LoginEvent::SetCompression(16) => {}
            other => panic!("SetCompression bekleniyordu: {other:?}"),
        }
        assert_eq!(conn.compression_threshold, 16);
        match conn.read_login_event().unwrap() {
            LoginEvent::Success { uuid, username } => {
                assert_eq!(uuid, [9u8; 16]);
                assert_eq!(username, "ZorluOyuncu");
            }
            other => panic!("Success bekleniyordu: {other:?}"),
        }

        server.join().unwrap();
    }

    /// Eşik sonrası küçük paket: uzunluk 0 önekiyle ham gider.
    #[test]
    fn small_packet_after_compression_uses_zero_prefix() {
        use crate::varint::write_varint;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = read_frame(&mut sock).unwrap();
            let _ = read_frame(&mut sock).unwrap();

            let mut body = Vec::new();
            write_varint(&mut body, LOGIN_SET_COMPRESSION);
            write_varint(&mut body, 256);
            write_frame(&mut sock, &body).unwrap();

            // Küçük disconnect → payload < 256 → [00] + ham
            let mut payload = Vec::new();
            write_varint(&mut payload, LOGIN_DISCONNECT);
            write_string(&mut payload, "tamam");
            let mut frame = Vec::new();
            write_varint(&mut frame, 0); // veri uzunluğu 0 = ham
            frame.extend_from_slice(&payload);
            write_frame(&mut sock, &frame).unwrap();
        });

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "127.0.0.1", addr.port(), NEXT_LOGIN).unwrap();
        conn.login_start("Alex", [0u8; 16]).unwrap();
        let _ = conn.read_login_event().unwrap(); // SetCompression(256)
        match conn.read_login_event().unwrap() {
            LoginEvent::Disconnect(msg) => assert_eq!(msg, "tamam"),
            other => panic!("Disconnect bekleniyordu: {other:?}"),
        }

        server.join().unwrap();
    }

    /// Eşik sonrası büyük paket: zlib sıkıştırılır ve çözülür.
    #[test]
    fn large_packet_after_compression_is_compressed() {
        use crate::deflate::zlib_compress;
        use crate::varint::write_varint;

        let big_msg = "Craftya çok büyük bir mesaj! ".repeat(20); // ~580 bayt
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = {
            let big_msg = big_msg.clone();
            thread::spawn(move || {
                let (mut sock, _) = listener.accept().unwrap();
                let _ = read_frame(&mut sock).unwrap();
                let _ = read_frame(&mut sock).unwrap();

                let mut body = Vec::new();
                write_varint(&mut body, LOGIN_SET_COMPRESSION);
                write_varint(&mut body, 8);
                write_frame(&mut sock, &body).unwrap();

                let mut payload = Vec::new();
                write_varint(&mut payload, LOGIN_DISCONNECT);
                write_string(&mut payload, &big_msg);
                assert!(payload.len() >= 8);
                let compressed = zlib_compress(&payload);
                let mut frame = Vec::new();
                write_varint(&mut frame, payload.len() as i32); // sıkıştırılmamış boyut
                frame.extend_from_slice(&compressed);
                write_frame(&mut sock, &frame).unwrap();
            })
        };

        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.handshake(767, "127.0.0.1", addr.port(), NEXT_LOGIN).unwrap();
        conn.login_start("Alex", [0u8; 16]).unwrap();
        let _ = conn.read_login_event().unwrap(); // SetCompression(8)
        match conn.read_login_event().unwrap() {
            LoginEvent::Disconnect(msg) => assert_eq!(msg, big_msg),
            other => panic!("Disconnect bekleniyordu: {other:?}"),
        }

        server.join().unwrap();
    }

    /// write_varint_to bağlantı üzerinden gönderilebilir (yazma yolu testi).
    #[test]
    fn send_packet_writes_valid_frame() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let frame = read_frame(&mut sock).unwrap();
            let mut r = ByteReader::new(&frame);
            assert_eq!(r.varint().unwrap(), 0x2A);
            assert_eq!(r.rest(), "gövde".as_bytes());
        });
        let mut conn = Connection::connect("127.0.0.1", addr.port()).unwrap();
        conn.send_packet(0x2A, "gövde".as_bytes()).unwrap();
        server.join().unwrap();
    }

    /// read_varint dışa aktarımı kullanılıyor mu (kod sağlığı).
    #[test]
    fn varint_reexport_works() {
        let mut buf = Vec::new();
        crate::varint::write_varint(&mut buf, 5);
        let mut cur = std::io::Cursor::new(buf);
        assert_eq!(read_varint(&mut cur).unwrap(), 5);
    }
}
