//! What a compositor says about pictures in the memory of a decoder.
//!
//! This needs a Wayland session and the main thread, so it only runs with
//! `RXUI_TEST_NATIVE_WINDOW=1`. It shows a window for a moment.
#[cfg(not(all(target_os = "linux", feature = "window")))]
fn main() {}

#[cfg(all(target_os = "linux", feature = "window"))]
fn main() {
    if std::env::var("RXUI_TEST_NATIVE_WINDOW").as_deref() != Ok("1") {
        println!("skipped, set RXUI_TEST_NATIVE_WINDOW=1 to run");
        return;
    }
    linux::a_refusal_says_why_and_a_copy_still_works();
    println!("ok");
}

#[cfg(all(target_os = "linux", feature = "window"))]
mod linux {
    use rxui_slice::{
        Entity, Ui, View,
        engine::Engine,
        host::{
            Colors, Dmabuf, DmabufFormat, DmabufPlane, Graphics, Host, Matrix, Picture, Refusal,
            Report, WindowOptions,
        },
    };
    use std::{cell::Cell, os::fd::AsFd as _, rc::Rc, time::Duration};

    struct Empty;
    impl View for Empty {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block().width(10.).height(10.);
        }
    }

    pub fn a_refusal_says_why_and_a_copy_still_works() {
        let mut host = Host::new(Engine::new(), Graphics::Cpu).unwrap();
        let (stream, writer) = host.video();
        let formats = writer.formats().to_vec();
        let known = *(formats.iter())
            .find(|f| f.format == DmabufFormat::NV12)
            .expect("this test needs a compositor that takes NV12 as a dmabuf");
        // Memory with the right size, but not of a card.
        let file = std::env::current_exe()
            .and_then(std::fs::File::open)
            .unwrap();
        let import = |format, size: [u32; 2], colors| {
            let planes = [0, size[0] * size[1]].map(|offset| DmabufPlane {
                file: file.as_fd(),
                offset,
                stride: size[0],
            });
            let source = Dmabuf {
                size,
                format,
                planes: &planes,
                colors,
            };
            writer.import(&source).map(drop)
        };
        // Tiles of a vendor that does not exist.
        let unknown = DmabufFormat {
            modifier: 0x7f00_0000_0000_0001,
            ..known
        };
        assert!(!formats.contains(&unknown));
        assert_eq!(import(unknown, [64, 64], None), Err(Refusal::Format));
        assert_eq!(import(known, [63, 64], None), Err(Refusal::Invalid));
        let strange = Colors {
            matrix: Matrix::Bt2020,
            is_full_range: true,
        };
        let colors = import(known, [64, 64], Some(strange));
        assert!(
            matches!(colors, Err(Refusal::Colors | Refusal::Memory)),
            "{colors:?}"
        );
        // The compositor answers, and the connection goes on.
        for _ in 0..3 {
            assert_eq!(import(known, [64, 64], None), Err(Refusal::Memory));
        }
        // A stream of a window without layers would say `NoPlace`.
        let options = WindowOptions {
            video: Some(stream),
            ..WindowOptions::default()
        };
        host.open(options, &Entity::new(Empty));
        let shown = Rc::new(Cell::new(0));
        host.on_report({
            let shown = shown.clone();
            move |report| {
                if let Report::Frame {
                    picture: Some(_), ..
                } = report
                {
                    shown.set(shown.get() + 1);
                }
            }
        });
        let stopper = host.stopper();
        let source = std::thread::spawn(move || {
            for luma in 0..20 {
                writer.send(Picture {
                    size: [64, 64],
                    luma: vec![luma * 10; 64 * 64],
                    chroma: vec![128; 64 * 32],
                });
                std::thread::sleep(Duration::from_millis(30));
            }
            stopper.stop();
        });
        host.run().unwrap();
        source.join().unwrap();
        assert!(shown.get() > 5, "{} copies were shown", shown.get());
    }
}
