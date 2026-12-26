use super::Test;
use crate::{Align, AnyUi, Justify, Ui, Value, View, tree::Kind};

/// A view made of a function, for layouts without state.
struct Plain(fn(&mut Ui<'_, Plain>));
impl View for Plain {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        (self.0)(ui);
    }
}
/// The rectangles of all elements with a text, in the order of the tree. The window is 400 by
/// 300, and a character is 7 by 20.
fn rects(f: fn(&mut Ui<'_, Plain>)) -> Vec<(String, [f32; 4])> {
    let t = Test::new(Plain(f));
    let all = t.elements().into_iter();
    all.map(|e| {
        let text = t.window.tree.texts[e as usize].as_str().to_owned();
        (text, t.rect(e))
    })
    .filter(|(text, _)| !text.is_empty())
    .collect()
}
fn check(f: fn(&mut Ui<'_, Plain>), expected: &[(&str, [f32; 4])]) {
    let got = rects(f);
    let got: Vec<_> = got.iter().map(|(t, r)| (t.as_str(), *r)).collect();
    assert_eq!(got, expected);
}

#[test]
fn rows_give_the_rest_to_children_that_fill() {
    check(
        |ui| {
            ui.row().width(300.).gap(10.).padding(5.).show(|ui| {
                ui.label("ab");
                ui.label("f1").fill_width();
                ui.label("f3").fill_width_weight(3.);
                ui.label("cd").width(46.).margin(5.);
            });
        },
        &[
            ("ab", [5., 5., 14., 20.]),
            // 290 - 30 for gaps - 14 - 56 = 190
            ("f1", [29., 5., 47.5, 20.]),
            ("f3", [86.5, 5., 142.5, 20.]),
            ("cd", [244., 10., 46., 20.]),
        ],
    );
}
#[test]
fn minimum_and_maximum_change_the_sharing() {
    check(
        |ui| {
            ui.row().width(300.).show(|ui| {
                ui.label("a").fill_width().max_width(50.);
                ui.label("b").fill_width();
                ui.label("c").fill_width().min_width(180.);
            });
        },
        &[
            ("a", [0., 0., 50., 20.]),
            ("b", [50., 0., 70., 20.]),
            ("c", [120., 0., 180., 20.]),
        ],
    );
}
#[test]
fn children_that_shrink_get_what_is_left() {
    check(
        |ui| {
            ui.row().width(100.).show(|ui| {
                ui.label("fixed").width(30.);
                // 140, 14 and 140 wide by themselves: the short one keeps its size.
                ui.label("aaaaaaaaaaaaaaaaaaaa").shrink_width();
                ui.label("bb").shrink_width();
                ui.label("cccccccccccccccccccc").shrink_width();
            });
            ui.row().width(100.).show(|ui| {
                ui.label("dd").shrink_width();
                ui.label("ee");
            });
        },
        &[
            ("fixed", [0., 0., 30., 20.]),
            ("aaaaaaaaaaaaaaaaaaaa", [30., 0., 28., 20.]),
            ("bb", [58., 0., 14., 20.]),
            ("cccccccccccccccccccc", [72., 0., 28., 20.]),
            ("dd", [0., 20., 14., 20.]),
            ("ee", [14., 20., 14., 20.]),
        ],
    );
}
#[test]
fn text_wraps_or_is_cut() {
    let t = Test::new(Plain(|ui| {
        ui.label("abcdefgh").width(35.).wrap();
        ui.label("ijklmnop").width(35.);
    }));
    assert_eq!(t.rect(t.find("abcdefgh")), [0., 0., 35., 40.]);
    assert_eq!(t.rect(t.find("ijklmnop")), [0., 40., 35., 20.]);
    assert_eq!(t.screen.text(), "abcde fgh ijkl…");
}
#[test]
fn alignment_and_justification() {
    check(
        |ui| {
            ui.row()
                .width(200.)
                .height(60.)
                .align(Align::Center)
                .justify(Justify::SpaceBetween)
                .show(|ui| {
                    ui.label("a");
                    ui.label("b").align_self(Align::Start, Align::End);
                    ui.label("c");
                });
            ui.column()
                .width(100.)
                .height(60.)
                .align(Align::End)
                .justify(Justify::End)
                .show(|ui| {
                    ui.label("dd");
                });
            ui.row().fill_width().show(|ui| {
                ui.label("e");
                ui.spacer();
                ui.label("f");
            });
        },
        &[
            ("a", [0., 20., 7., 20.]),
            ("b", [96.5, 40., 7., 20.]),
            ("c", [193., 20., 7., 20.]),
            ("dd", [86., 100., 14., 20.]),
            ("e", [0., 120., 7., 20.]),
            ("f", [393., 120., 7., 20.]),
        ],
    );
}
#[test]
fn fractions_are_parts_of_the_limit() {
    check(
        |ui| {
            ui.row().width(200.).height(100.).show(|ui| {
                ui.label("a").width_fraction(0.25).height_fraction(0.5);
                ui.label("b").width_fraction(0.5);
            });
        },
        &[("a", [0., 0., 50., 50.]), ("b", [50., 0., 100., 20.])],
    );
}
#[test]
fn a_menu_is_as_wide_as_its_widest_item() {
    check(
        |ui| {
            ui.column()
                .align_self(Align::Start, Align::Start)
                .padding(4.)
                .show(|ui| {
                    ui.label("Open").fill_width();
                    ui.row().fill_width().show(|ui| {
                        ui.label("Save as");
                        ui.spacer();
                        ui.label("S").margin_left(20.);
                    });
                    ui.label("Quit").fill_width();
                });
        },
        &[
            ("Open", [4., 4., 76., 20.]),
            ("Save as", [4., 24., 49., 20.]),
            ("S", [73., 24., 7., 20.]),
            ("Quit", [4., 44., 76., 20.]),
        ],
    );
}
#[test]
fn children_that_fill_take_the_size_that_the_others_decide() {
    // The smallest size also counts for children that all fill.
    check(
        |ui| {
            ui.column()
                .align_self(Align::Start, Align::Start)
                .min_width(50.)
                .padding(5.)
                .show(|ui| {
                    ui.label("a").fill_width();
                    ui.block().fill_width().height(5.);
                    ui.stack().fill_width().show(|ui| {
                        ui.label("b").align_self(Align::End, Align::Start);
                    });
                });
        },
        &[("a", [5., 5., 40., 20.]), ("b", [38., 30., 7., 20.])],
    );
    check(
        |ui| {
            ui.stack()
                .align_self(Align::Start, Align::Start)
                .min_width(50.)
                .min_height(40.)
                .show(|ui| {
                    ui.label("a").fill();
                });
        },
        &[("a", [0., 0., 50., 40.])],
    );
    // A menu whose items fit their text, with a separator and a note that wraps.
    check(
        |ui| {
            ui.column()
                .align_self(Align::Start, Align::Start)
                .padding(4.)
                .show(|ui| {
                    ui.label("Open");
                    ui.block().fill_width().height(1.);
                    ui.label("Save as");
                    ui.label("wraps here").fill_width().wrap();
                });
            // A badge with a background, and a line that fills one axis.
            ui.stack()
                .align_self(Align::Start, Align::Start)
                .padding(2.)
                .show(|ui| {
                    ui.label("|").fill();
                    ui.label("badge").margin(3.);
                    ui.label("_").fill_width().height(5.);
                });
        },
        &[
            ("Open", [4., 4., 28., 20.]),
            ("Save as", [4., 25., 49., 20.]),
            ("wraps here", [4., 45., 49., 40.]),
            ("|", [2., 91., 41., 26.]),
            ("badge", [5., 94., 35., 20.]),
            ("_", [2., 91., 41., 5.]),
        ],
    );
}
#[test]
fn a_row_that_fits_is_not_wider_than_its_content() {
    check(
        |ui| {
            ui.row().align_self(Align::Start, Align::Start).show(|ui| {
                ui.label("name").fill_width();
                ui.label("|").fill_height();
                ui.label("high").height(50.);
            });
            // A minimum gives room to share, and a small limit takes it.
            ui.row()
                .align_self(Align::Start, Align::Start)
                .min_width(100.)
                .show(|ui| {
                    ui.label("a").fill_width();
                    ui.label("bb");
                });
            ui.row()
                .align_self(Align::Start, Align::Start)
                .max_width(30.)
                .show(|ui| {
                    ui.label("cccccc").fill_width();
                    ui.label("dd");
                });
            // The text that shares the row decides its height, and the line takes it.
            ui.row()
                .align_self(Align::Start, Align::Start)
                .width(35.)
                .show(|ui| {
                    ui.label("l").fill_height();
                    ui.label("eeeeeeee").fill_width().wrap();
                });
        },
        &[
            ("name", [0., 0., 28., 20.]),
            ("|", [28., 0., 7., 50.]),
            ("high", [35., 0., 28., 50.]),
            ("a", [0., 50., 86., 20.]),
            ("bb", [86., 50., 14., 20.]),
            ("cccccc", [0., 70., 16., 20.]),
            ("dd", [16., 70., 14., 20.]),
            ("l", [0., 90., 7., 40.]),
            ("eeeeeeee", [7., 90., 28., 40.]),
        ],
    );
}
#[test]
fn a_change_in_a_menu_reaches_all_items() {
    struct Menu(Value<String>);
    impl View for Menu {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .align_self(Align::Start, Align::Start)
                .show(|ui| {
                    ui.row().fill_width().show(|ui| {
                        ui.label(&self.0);
                    });
                    ui.label("fill").fill_width();
                });
        }
    }
    let text = Value::new("abcdef".to_owned());
    let mut t = Test::new(Menu(text.clone()));
    for (new, width) in [("abcdefghij", 70.), ("a", 28.), ("abcde", 35.)] {
        text.set(new.to_owned());
        t.frame();
        assert_eq!(t.rect(t.find("fill"))[2], width, "{new}");
    }
}
#[test]
fn children_fill_the_height_that_the_others_give() {
    // Without a limit for the height, inside a scroll area, the highest child decides.
    check(
        |ui| {
            ui.scroll().width(200.).height(100.).show(|ui| {
                ui.row().show(|ui| {
                    ui.label("abcdef").width(14.).wrap();
                    ui.label("|").fill_height();
                });
            });
        },
        &[("abcdef", [0., 0., 14., 60.]), ("|", [14., 0., 7., 60.])],
    );
}
#[test]
fn stacks_align_and_offset() {
    check(
        |ui| {
            ui.stack().width(100.).height(100.).padding(10.).show(|ui| {
                ui.label("a").align_self(Align::Center, Align::End);
                ui.label("b").offset([-15., 5.]);
                ui.label("c").fill_width().margin(3.);
            });
        },
        &[
            ("a", [46.5, 70., 7., 20.]),
            ("b", [-5., 15., 7., 20.]),
            ("c", [13., 13., 74., 20.]),
        ],
    );
}
#[test]
fn layout_stops_where_nothing_changes() {
    struct Deep(Value<String>, Value<String>);
    impl View for Deep {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.row().width(200.).show(|ui| {
                    ui.row().show(|ui| {
                        ui.label(&self.0);
                    });
                    ui.label("next");
                });
                ui.column().show(|ui| {
                    ui.label("much longer text");
                    ui.label(&self.1);
                });
            });
        }
    }
    let (a, b) = (Value::new("a".to_owned()), Value::new("b".to_owned()));
    let mut t = Test::new(Deep(a.clone(), b.clone()));
    a.set("abc".to_owned());
    // The label, its row, and the row with a fixed width.
    assert_eq!(t.frame().laid_out, 3);
    assert_eq!(t.rect(t.find("next"))[0], 21.);
    // The column stays as wide as its other child.
    b.set("bcd".to_owned());
    assert_eq!(t.frame().laid_out, 2);
    // The same width again: only the label.
    b.set("xyz".to_owned());
    assert_eq!(t.frame().laid_out, 1);
    t.compare_with_new("after changes");
}
#[test]
fn a_canvas_scales_without_layout() {
    let mut t = Test::new(Plain(|ui| {
        ui.scaled([200., 100.]).show(|ui| {
            ui.label("ab").offset([100., 50.]);
        });
    }));
    let glyph = |t: &Test<Plain>| t.screen.shown()[0].rect;
    // 400 by 300: scaled by 2, with 50 above and below.
    assert_eq!(glyph(&t), [200., 150., 14., 40.]);
    t.window.resize([200., 300.], 1.);
    let frame = t.frame();
    assert_eq!(glyph(&t), [100., 150., 7., 20.]);
    // The root and the canvas, but not its content.
    assert_eq!((frame.laid_out, frame.bindings, frame.parts), (2, 0, 0));
}
#[test]
fn sized_content_follows_its_area() {
    struct Bar;
    impl View for Bar {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.sized(|_, [width, _], ui| {
                ui.label(if width < 300. { "narrow" } else { "wide" });
            });
            ui.part(|_, ui| {
                let [width, _] = ui.window_size();
                ui.label(format!("{width}"));
            });
        }
    }
    let mut t = Test::new(Bar);
    assert_eq!(t.screen.text(), "wide 400");
    t.window.resize([250., 100.], 1.);
    assert_eq!(t.text(), "narrow 250");
    assert_eq!(t.rect(t.kind(Kind::Sized)), [0., 0., 250., 80.]);
}
#[test]
fn a_size_that_depends_on_itself_ends() {
    struct Loop;
    impl View for Loop {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().show(|ui| {
                ui.sized(|_, [_, height], ui| {
                    ui.block().height(height + 1.);
                });
            });
        }
    }
    super::logged();
    let mut t = Test::<Loop> {
        view: crate::Entity::new(Loop),
        window: crate::Window::new(&crate::Entity::new(Loop), [100., 100.], 1.),
        engine: Default::default(),
        screen: Default::default(),
        #[cfg(feature = "accessibility")]
        reader: None,
    };
    // Each frame goes on for a while, and then it is one mistake and no more work.
    let mut frames = 0;
    while t.window.needs_frame() {
        t.window.frame(&mut t.engine);
        t.window.scene();
        frames += 1;
        assert!(frames < 10);
    }
    assert_eq!(super::logged().len(), 1);
}

#[test]
fn containers_take_the_size_of_their_parent() {
    fn sizes(f: fn(&mut Ui<'_, Plain>), kind: Kind) -> Vec<[f32; 2]> {
        let t = Test::new(Plain(f));
        let all = t.elements().into_iter();
        all.filter(|e| t.window.tree.heads[*e as usize].kind == kind)
            .map(|e| [t.rect(e)[2], t.rect(e)[3]])
            .collect()
    }
    // One container fills the window. In a column a child gets the width, in a row the height.
    let page: fn(&mut Ui<'_, Plain>) = |ui| {
        ui.column().padding(10.).show(|ui| {
            ui.row().height(50.).show(|ui| {
                ui.stack().width(30.).show(|_| {});
            });
            ui.stack().show(|ui| {
                ui.label("text");
            });
            ui.stack()
                .align_self(Align::Start, Align::Start)
                .show(|ui| {
                    ui.label("text");
                });
            ui.scroll().height(40.).show(|ui| {
                ui.stack().margin(5.).height(7.).show(|_| {});
            });
        });
    };
    assert_eq!(sizes(page, Kind::Column)[1..], [[400., 300.]]);
    assert_eq!(sizes(page, Kind::Row), [[380., 50.]]);
    let expected = [[30., 50.], [380., 20.], [28., 20.], [370., 7.]];
    assert_eq!(sizes(page, Kind::Stack), expected);
    // A parent that aligns its children leaves them their size.
    let aligned: fn(&mut Ui<'_, Plain>) = |ui| {
        ui.column().align(Align::Start).show(|ui| {
            ui.stack().show(|ui| {
                ui.label("text");
            });
        });
    };
    assert_eq!(sizes(aligned, Kind::Stack), [[28., 20.]]);
    // A stack gives both, but an input is never higher than its line.
    let stacked: fn(&mut Ui<'_, Plain>) = |ui| {
        ui.stack().width(200.).height(100.).show(|ui| {
            ui.row().show(|_| {});
            ui.row().align_self(Align::End, Align::Start).show(|ui| {
                ui.label("ab");
            });
            ui.block();
        });
        ui.label("below");
    };
    assert_eq!(sizes(stacked, Kind::Row), [[200., 100.], [14., 20.]]);
    assert_eq!(sizes(stacked, Kind::Stack)[1..], [[200., 100.]]);
}
#[test]
fn containers_in_a_parent_that_fits_are_as_wide_as_the_widest() {
    check(
        |ui| {
            ui.column()
                .align_self(Align::Start, Align::Start)
                .padding(4.)
                .show(|ui| {
                    ui.row().show(|ui| {
                        ui.label("Copy");
                        ui.spacer();
                        ui.label("C");
                    });
                    ui.row().show(|ui| {
                        ui.label("Save as");
                        ui.spacer();
                        ui.label("S").margin_left(20.);
                    });
                });
        },
        &[
            ("Copy", [4., 4., 28., 20.]),
            ("C", [73., 4., 7., 20.]),
            ("Save as", [4., 24., 49., 20.]),
            ("S", [73., 24., 7., 20.]),
        ],
    );
}
#[test]
fn deep_containers_that_fit_need_little_work() {
    struct Deep(Value<String>);
    impl View for Deep {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            fn nest(ui: &mut Ui<'_, Deep>, text: &Value<String>, depth: u32) {
                if depth == 0 {
                    ui.label(text);
                    return;
                }
                let parent = match depth % 2 {
                    0 => ui.column(),
                    _ => ui.row(),
                };
                parent.show(|ui| nest(ui, text, depth - 1));
            }
            ui.column()
                .align_self(Align::Start, Align::Start)
                .show(|ui| nest(ui, &self.0, 20));
            ui.label("other");
        }
    }
    let text = Value::new("a".to_owned());
    let mut t = Test::new(Deep(text.clone()));
    text.set("abcd".to_owned());
    let laid_out = t.frame().laid_out;
    assert!(laid_out <= 70, "{laid_out} for 23 elements");
    t.compare_with_new("another text");
}

#[test]
fn a_wrap_container_starts_a_new_line_where_the_room_ends() {
    check(
        |ui| {
            ui.wrap()
                .width(110.)
                .padding(5.)
                .gap_x(10.)
                .gap_y(4.)
                .show(|ui| {
                    ui.label("first");
                    ui.label("second");
                    // 35 + 10 + 42 = 87, and this needs 24 more.
                    ui.label("ab").height(30.);
                    ui.label("bottom").align_self(Align::Start, Align::End);
                    ui.label("whole").fill_width();
                    ui.label("much wider than a line");
                    ui.label("z");
                });
            ui.label("below");
        },
        &[
            ("first", [5., 5., 35., 20.]),
            ("second", [50., 5., 42., 20.]),
            ("ab", [5., 29., 14., 30.]),
            ("bottom", [29., 39., 42., 20.]),
            ("whole", [5., 63., 100., 20.]),
            ("much wider than a line", [5., 87., 154., 20.]),
            ("z", [5., 111., 7., 20.]),
            ("below", [0., 136., 35., 20.]),
        ],
    );
}
#[test]
fn a_wrap_container_takes_what_a_row_leaves() {
    check(
        |ui| {
            ui.row().width(100.).show(|ui| {
                ui.label("tags").width(40.);
                ui.wrap().gap(2.).justify(Justify::End).show(|ui| {
                    ui.label("abc");
                    ui.label("abc");
                    ui.label("abcde");
                    ui.label("ab");
                });
            });
            // Its widest line decides the width, if the parent does not.
            ui.wrap()
                .max_width(60.)
                .align_self(Align::End, Align::Start)
                .show(|ui| {
                    ui.label("12345");
                    ui.label("67");
                    ui.label("890");
                });
        },
        &[
            ("tags", [0., 0., 40., 20.]),
            ("abc", [47., 0., 21., 20.]),
            ("abc", [70., 0., 21., 20.]),
            ("abcde", [40., 22., 35., 20.]),
            ("ab", [77., 22., 14., 20.]),
            ("12345", [351., 42., 35., 20.]),
            ("67", [386., 42., 14., 20.]),
            ("890", [351., 62., 21., 20.]),
        ],
    );
}
#[test]
fn children_can_be_as_high_as_their_line() {
    let page: fn(&mut Ui<'_, Plain>) = |ui| {
        ui.wrap().width(100.).show(|ui| {
            ui.column().width(30.).show(|ui| {
                ui.label("a").fill_height();
            });
            ui.block().width(30.).fill_height();
            ui.label("b").height(50.);
            ui.column().width(60.).show(|ui| {
                ui.label("c");
            });
        });
    };
    let t = Test::new(Plain(page));
    let rects = |kind| -> Vec<_> {
        let all = t.elements().into_iter();
        all.filter(|e| t.window.tree.heads[*e as usize].kind == kind)
            .map(|e| t.rect(e))
            .collect()
    };
    let columns = [[0., 0., 30., 50.], [0., 50., 60., 20.]];
    assert_eq!(rects(Kind::Column)[1..], columns);
    assert_eq!(rects(Kind::Stack), [[30., 0., 30., 50.]]);
}

#[test]
fn texts_of_a_row_stand_on_one_line() {
    // The baseline of a text is one font size below its top here, and a line is 1.4 of it high.
    check(
        |ui| {
            ui.row().padding(3.).align_baseline().show(|ui| {
                ui.label("small").font_size(10.);
                ui.label("large").font_size(30.);
                // The text of a button is in its middle.
                ui.button("button").font_size(10.).height(24.);
                ui.column().show(|ui| {
                    ui.block().width(5.).height(8.);
                    ui.label("inside").font_size(10.);
                    ui.label("below").font_size(10.);
                });
                ui.label("own")
                    .font_size(10.)
                    .align_self(Align::Start, Align::End);
            });
            ui.label("after");
        },
        &[
            // 30 for the large one, with 3 of padding.
            ("small", [3., 23., 25., 14.]),
            ("large", [28., 3., 75., 42.]),
            ("button", [103., 18., 54., 24.]),
            ("inside", [157., 23., 30., 14.]),
            ("below", [157., 37., 25., 14.]),
            // The second line of the column reaches further down than the large text.
            ("own", [187., 37., 15., 14.]),
            ("after", [0., 54., 35., 20.]),
        ],
    );
    let t = Test::new(Plain(|ui| {
        ui.row().height(60.).align_baseline().show(|ui| {
            ui.label("large").font_size(30.);
            // Without a text, the lower edge is on the line.
            ui.block().width(5.).height(8.);
            ui.scroll().width(5.).height(10.).show(|ui| {
                ui.label("no");
            });
            ui.column().width(5.).fill_height().show(|_| {});
        });
    }));
    let all: Vec<_> = t.elements().into_iter().map(|e| t.rect(e)).collect();
    for rect in [[75., 22., 5., 8.], [80., 20., 5., 10.], [85., 0., 5., 60.]] {
        assert!(all.contains(&rect), "{rect:?} is not in {all:?}");
    }
}
#[test]
fn a_moved_text_moves_its_row() {
    struct Moving([Value<f32>; 2]);
    impl View for Moving {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row().align_baseline().show(|ui| {
                ui.label("a");
                ui.column().height(50.).show(|ui| {
                    ui.block().bind_height(|this| this.0[0].get()).width(1.);
                    ui.stack().height(20.).show(|ui| {
                        ui.block().width(1.).height(1.);
                        ui.label("b")
                            .bind_font_size(|this| this.0[1].get())
                            .height(20.);
                    });
                });
            });
        }
    }
    let [height, size] = [Value::new(0.), Value::new(14.)];
    let mut t = Test::new(Moving([height.clone(), size.clone()]));
    let top = |t: &Test<Moving>| t.rect(t.find("a"))[1];
    assert_eq!(top(&t), 0.);
    // The column keeps its size, and in the end only the letters move.
    height.set(20.);
    t.frame();
    assert_eq!(top(&t), 20.);
    size.set(17.);
    t.frame();
    assert_eq!(top(&t), 23.);
    assert_eq!(t.frame().laid_out, 0);
}

/// Containers of any size, with texts that change.
struct Changing(Vec<Value<String>>, u64);
impl View for Changing {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        fn size<K>(e: crate::Element<'_, Ui<'_, Changing>, K>, r: &mut Random) {
            let e = match r.below(5) {
                0 | 1 => e.fill_width(),
                2 => e.width(60.),
                3 => e.shrink_width(),
                _ => e,
            };
            let e = match r.below(8) {
                0 => e.align_self(Align::Center, Align::End),
                _ => e,
            };
            match r.below(4) {
                0 | 1 => e.fill_height(),
                2 => e.min_height(30.),
                _ => e,
            };
        }
        fn add(ui: &mut Ui<'_, Changing>, r: &mut Random, texts: &[Value<String>], depth: u32) {
            for i in 0..1 + r.below(3) {
                if depth == 0 || r.below(3) == 0 {
                    let label = ui.label(&texts[(i + r.below(6)) as usize % texts.len()]);
                    let label = match r.below(4) {
                        0 => label.font_size(20.),
                        _ => label,
                    };
                    size(if r.below(2) == 0 { label.wrap() } else { label }, r);
                    continue;
                }
                let kind = r.below(4);
                // The sizes come first, so that each window draws the same numbers.
                let mut inside = Random(r.0 ^ 77);
                match kind {
                    0 if r.below(4) == 0 => size(ui.row().align(Align::Center), r),
                    0 if r.below(3) == 0 => size(ui.row().align_baseline(), r),
                    0 => size(ui.row(), r),
                    1 if r.below(4) == 0 => size(ui.column().align(Align::End), r),
                    1 => size(ui.column(), r),
                    2 if r.below(4) == 0 => size(ui.wrap().align(Align::End), r),
                    2 => size(ui.wrap().gap_x(3.), r),
                    _ => size(ui.stack(), r),
                }
                let last = ui.recorder(crate::seal::CORE).nodes.len() as u32 - 1;
                let parent = ui.recorder(crate::seal::CORE).open(last);
                add(ui, &mut inside, texts, depth - 1);
                ui.recorder(crate::seal::CORE).close(parent);
            }
        }
        add(ui, &mut Random(self.1), &self.0, 4);
    }
}
#[test]
fn a_changed_layout_is_that_of_a_new_window() {
    for seed in 0..400 {
        let r = &mut Random(seed + 9000);
        let texts: Vec<_> = (0..4).map(|i| Value::new("x".repeat(i * 3))).collect();
        let mut t = Test::new(Changing(texts.clone(), seed));
        for step in 0..12 {
            let text = "x".repeat(r.below(14) as usize);
            texts[r.below(4) as usize].set(text);
            t.frame();
            let new = Test::of(&t.view, [400., 300.]);
            let rects = |t: &Test<Changing>| -> Vec<_> {
                t.elements().into_iter().map(|e| t.rect(e)).collect()
            };
            assert_eq!(rects(&t), rects(&new), "seed {seed}, step {step}");
        }
    }
}

mod taffy_agrees {
    use super::super::FakeText;
    use crate::{Align, Justify, Ui, View, Window, tree::NONE, view::Element};
    use taffy::prelude as tf;
    use taffy::prelude::{FromLength, FromPercent, TaffyAuto, TaffyZero};

    /// Small, fast and the same on each computer.
    pub struct Random(pub u64);
    impl Random {
        pub fn below(&mut self, n: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as u32) % n
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Size {
        Fit,
        Fixed(f32),
        Fill(f32),
        Fraction(f32),
    }
    #[derive(Clone, Debug)]
    struct Spec {
        row: bool,
        /// With several lines, which only rows have here.
        wraps: bool,
        size: [Size; 2],
        min: [f32; 2],
        max: Option<[f32; 2]>,
        padding: f32,
        margin: f32,
        gap: f32,
        /// None if it is 0: containers without a size of their own stretch then.
        align: u32,
        justify: u32,
        /// Characters of a label, which has no children.
        text: Option<usize>,
        children: Vec<Spec>,
    }
    /// `known` tells which axes of the parent do not depend on its content. Only there both
    /// models agree about children that fill or take a part.
    fn spec(r: &mut Random, depth: u32, known: [bool; 2], row_parent: bool) -> Spec {
        let is_text = depth == 0 || r.below(3) == 0;
        let mut size = [0, 1].map(|axis| {
            let main = row_parent == (axis == 0);
            match r.below(6) {
                0 | 1 => Size::Fixed(r.below(120) as f32),
                2 if known[axis] && main => Size::Fill(1. + r.below(3) as f32),
                2 | 3 if known[axis] && !main => Size::Fill(1.),
                4 if known[axis] => Size::Fraction(r.below(5) as f32 / 8.),
                _ => Size::Fit,
            }
        });
        let margin = r.below(3) as f32 * 2.;
        if margin > 0. {
            size = size.map(|s| match s {
                Size::Fraction(_) => Size::Fit,
                other => other,
            });
        }
        if is_text && r.below(2) == 0 {
            size = [Size::Fit; 2];
        }
        let inside = [0, 1].map(|a| size[a] != Size::Fit);
        let row = r.below(2) == 0;
        // Taffy looks for a width where this takes the one that there is.
        let wraps = row && inside[0] && r.below(2) == 0;
        let count = if is_text { 0 } else { r.below(5) };
        // CSS makes no element smaller than its padding, and this layout does.
        let roomy = size.iter().all(|s| match s {
            Size::Fit => true,
            Size::Fixed(n) => *n >= 12.,
            _ => false,
        });
        // A child that fills up to a maximum is aligned here, but always at the start in CSS.
        let cross = size[if row_parent { 1 } else { 0 }];
        // Taffy also forgets a maximum when it adds up the content of a parent that fits it.
        let limited = !matches!(cross, Size::Fill(_)) && known == [true; 2];
        let limited = limited && r.below(3) == 0;
        let min = [0; 2].map(|_| {
            if r.below(5) == 0 {
                r.below(60) as f32
            } else {
                0.
            }
        });
        Spec {
            row,
            wraps,
            size,
            min,
            max: limited.then(|| [0, 1].map(|a| min[a] + 12. + r.below(90) as f32)),
            padding: if roomy { r.below(3) as f32 * 3. } else { 0. },
            margin,
            gap: r.below(3) as f32 * 4.,
            align: r.below(4),
            justify: r.below(4),
            text: is_text.then(|| r.below(12) as usize),
            children: (0..count)
                // Children that fill have a line of their own here, and share one in CSS.
                .map(|_| spec(r, depth - 1, if wraps { [false; 2] } else { inside }, row))
                .collect(),
        }
    }

    struct Tree(Spec);
    impl View for Tree {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            show(ui, &self.0);
        }
    }
    fn common<'u, 'a, K>(
        mut e: Element<'u, Ui<'a, Tree>, K>,
        s: &Spec,
    ) -> Element<'u, Ui<'a, Tree>, K> {
        e = match s.size[0] {
            Size::Fit => e,
            Size::Fixed(n) => e.width(n),
            Size::Fill(w) => e.fill_width_weight(w),
            Size::Fraction(f) => e.width_fraction(f),
        };
        e = match s.size[1] {
            Size::Fit => e,
            Size::Fixed(n) => e.height(n),
            Size::Fill(w) => e.fill_height_weight(w),
            Size::Fraction(f) => e.height_fraction(f),
        };
        if let Some([w, h]) = s.max {
            e = e.max_width(w).max_height(h);
        }
        e.min_width(s.min[0])
            .min_height(s.min[1])
            .padding(s.padding)
            .margin(s.margin)
    }
    const JUSTIFY: [Justify; 4] = [
        Justify::Start,
        Justify::Center,
        Justify::End,
        Justify::SpaceBetween,
    ];
    fn show(ui: &mut Ui<'_, Tree>, s: &Spec) {
        if let Some(n) = s.text {
            common(ui.label("x".repeat(n)), s);
            return;
        }
        if s.wraps {
            let line = match s.align {
                0 => ui.wrap(),
                n => (ui.wrap()).align([Align::Start, Align::Center, Align::End][n as usize - 1]),
            };
            common(line, s)
                .gap(s.gap)
                .justify(JUSTIFY[s.justify as usize])
                .show(|ui| {
                    for child in &s.children {
                        show(ui, child);
                    }
                });
            return;
        }
        let line = if s.row { ui.row() } else { ui.column() };
        let line = match s.align {
            0 => line,
            n => line.align([Align::Start, Align::Center, Align::End][n as usize - 1]),
        };
        let justify = JUSTIFY[s.justify as usize];
        common(line, s).gap(s.gap).justify(justify).show(|ui| {
            for child in &s.children {
                show(ui, child);
            }
        });
    }

    fn style(s: &Spec, row_parent: bool, stretch: bool) -> tf::Style {
        let length = tf::LengthPercentage::from_length;
        let mut style = tf::Style {
            flex_direction: match s.row {
                true => tf::FlexDirection::Row,
                false => tf::FlexDirection::Column,
            },
            flex_wrap: match s.wraps {
                true => tf::FlexWrap::Wrap,
                false => tf::FlexWrap::NoWrap,
            },
            align_content: tf::AlignContent::FLEX_START,
            // Nothing shrinks by itself.
            flex_shrink: 0.,
            min_size: tf::Size {
                width: tf::LengthPercentageAuto::from_length(s.min[0]),
                height: tf::LengthPercentageAuto::from_length(s.min[1]),
            },
            padding: tf::Rect {
                left: length(s.padding),
                right: length(s.padding),
                top: length(s.padding),
                bottom: length(s.padding),
            },
            margin: tf::Rect {
                left: tf::LengthPercentageAuto::from_length(s.margin),
                right: tf::LengthPercentageAuto::from_length(s.margin),
                top: tf::LengthPercentageAuto::from_length(s.margin),
                bottom: tf::LengthPercentageAuto::from_length(s.margin),
            },
            gap: tf::Size {
                width: length(s.gap),
                height: length(s.gap),
            },
            align_items: [
                tf::AlignItems::STRETCH,
                tf::AlignItems::FLEX_START,
                tf::AlignItems::SAFE_CENTER,
                tf::AlignItems::SAFE_FLEX_END,
            ][s.align as usize],
            justify_content: [
                tf::JustifyContent::FLEX_START,
                tf::JustifyContent::SAFE_CENTER,
                tf::JustifyContent::SAFE_FLEX_END,
                tf::JustifyContent::SPACE_BETWEEN,
            ][s.justify as usize],
            ..Default::default()
        };
        if let Some([w, h]) = s.max {
            style.max_size = tf::Size {
                width: tf::LengthPercentageAuto::from_length(w),
                height: tf::LengthPercentageAuto::from_length(h),
            };
        }
        // A text keeps its size where containers stretch.
        if stretch && s.text.is_some() {
            style.align_self = Some(tf::AlignSelf::FLEX_START);
        }
        for (axis, size) in s.size.into_iter().enumerate() {
            let dimension = match size {
                Size::Fit => tf::Dimension::AUTO,
                Size::Fixed(n) => tf::Dimension::from_length(n),
                Size::Fraction(f) => tf::Dimension::from_percent(f),
                Size::Fill(weight) => {
                    if row_parent == (axis == 0) {
                        style.flex_grow = weight;
                        style.flex_basis = tf::Dimension::ZERO;
                    } else {
                        style.align_self = Some(tf::AlignSelf::STRETCH);
                    }
                    tf::Dimension::AUTO
                }
            };
            match axis {
                0 => style.size.width = dimension,
                _ => style.size.height = dimension,
            }
        }
        style
    }
    fn add(tree: &mut tf::TaffyTree<usize>, s: &Spec, parent: &Spec) -> tf::NodeId {
        let style = style(s, parent.row, parent.align == 0);
        if let Some(n) = s.text {
            return tree.new_leaf_with_context(style, n).unwrap();
        }
        let children: Vec<_> = s.children.iter().map(|c| add(tree, c, s)).collect();
        tree.new_with_children(style, &children).unwrap()
    }

    /// A fraction is a part of the limit without the margin here, but of the whole parent in
    /// CSS. So the comparison leaves out fractions of children with a margin.
    fn compare(
        window: &Window,
        e: u32,
        tree: &tf::TaffyTree<usize>,
        node: tf::NodeId,
        s: &Spec,
        path: &str,
    ) -> Result<(), String> {
        let got = window.tree.geometry[e as usize];
        let want = tree.layout(node).unwrap();
        let want = [
            want.location.x,
            want.location.y,
            want.size.width,
            want.size.height,
        ];
        let mut got = [got.place[0], got.place[1], got.size[0], got.size[1]];
        // Without room for the padding, a child that stretches can be smaller than it here.
        for a in (0..2).filter(|a| s.size[*a] == Size::Fit) {
            let padding = 2. * s.padding;
            if got[2 + a] <= padding && want[2 + a] <= padding {
                got[2 + a] = want[2 + a];
            }
        }
        if got.iter().zip(want).any(|(a, b)| (a - b).abs() > 0.05) {
            return Err(format!("{path}: got {got:?}, Taffy has {want:?}"));
        }
        let mut child = window.tree.first_child(e);
        for (i, node) in tree.children(node).unwrap().into_iter().enumerate() {
            compare(
                window,
                child,
                tree,
                node,
                &s.children[i],
                &format!("{path}/{i}"),
            )?;
            child = window.tree.next_child(child, e);
        }
        assert_eq!(child, NONE);
        Ok(())
    }
    #[test]
    fn random_trees_have_the_same_layout() {
        let mut checked = 0;
        for seed in 0..4000 {
            let mut r = Random(seed);
            let mut root = spec(&mut r, 4, [false; 2], false);
            root.size = [Size::Fixed(400.), Size::Fixed(300.)];
            root.margin = 0.;
            let view = crate::Entity::new(Tree(root.clone()));
            let mut window = Window::new(&view, [400., 300.], 1.);
            window.set_checks(false);
            window.frame(&mut FakeText::default());
            let mut tree = tf::TaffyTree::new();
            tree.disable_rounding();
            let node = add(&mut tree, &root, &root);
            let available = tf::Size {
                width: tf::AvailableSpace::Definite(400.),
                height: tf::AvailableSpace::Definite(300.),
            };
            tree.compute_layout_with_measure(node, available, |input, _, n, style| {
                let size = n.map_or(tf::Size::ZERO, |n| tf::Size {
                    width: *n as f32 * 7.,
                    height: 20.,
                });
                taffy::compute_leaf_layout(
                    input,
                    style,
                    |_, _| 0.,
                    |known, _| tf::Size {
                        width: known.width.unwrap_or(size.width),
                        height: known.height.unwrap_or(size.height),
                    },
                )
            })
            .unwrap();
            let e = window.tree.first_child(window.tree.root);
            if let Err(difference) = compare(&window, e, &tree, node, &root, "root") {
                let mut parent = &root;
                let path = difference.split(':').next().unwrap_or_default();
                let steps: Vec<usize> = path.split('/').skip(1).flat_map(str::parse).collect();
                for step in steps.iter().rev().skip(1).rev() {
                    parent = &parent.children[*step];
                }
                panic!("seed {seed}, {difference}\nin {parent:?}");
            }
            checked += 1;
        }
        assert_eq!(checked, 4000);
    }
}
pub(super) use taffy_agrees::Random;
#[test]
fn a_scroll_area_leaves_room_for_the_others() {
    struct Page(Value<f32>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().height(200.).show(|ui| {
                ui.block().height(30.);
                ui.scroll().show(|ui| {
                    ui.block().height(&self.0);
                });
                ui.block().height(20.);
            });
        }
    }
    let content = Value::new(50.);
    let mut t = Test::new(Page(content.clone()));
    let scroll = t.kind(Kind::Scroll);
    assert_eq!(t.rect(scroll)[3], 50.);
    content.set(1000.);
    t.frame();
    assert_eq!(t.rect(scroll)[3], 150.);
    content.set(60.);
    t.frame();
    assert_eq!(t.rect(scroll)[3], 60.);
}

#[test]
fn dividers_take_one_pixel_along_the_column_or_row() {
    check(
        |ui| {
            ui.column().show(|ui| {
                ui.divider();
                ui.row().height(30.).show(|ui| {
                    ui.divider().width(1.).fill_height();
                    ui.label("next");
                });
            });
        },
        &[("next", [1., 1., 28., 20.])],
    );
}

#[test]
fn grid_keeps_columns_aligned_in_a_partial_last_row() {
    check(
        |ui| {
            ui.grid(2)
                .width(220.)
                .padding(5.)
                .gap_x(10.)
                .gap_y(3.)
                .show(|ui| {
                    ui.label("a").height(34.);
                    ui.label("b").margin_x(4.).fill_width();
                    ui.label("c").fill_width();
                });
        },
        &[
            ("a", [5., 5., 7., 34.]),
            ("b", [119., 5., 92., 20.]),
            ("c", [5., 42., 100., 20.]),
        ],
    );
}

#[test]
fn a_grid_without_a_width_uses_the_widest_cell() {
    check(
        |ui| {
            ui.scroll()
                .axes(crate::ScrollAxes::Horizontal)
                .align(Align::Start)
                .show(|ui| {
                    ui.grid(2).gap(3.).show(|ui| {
                        ui.label("long");
                        ui.label("b").fill_width();
                    });
                });
        },
        &[("long", [0., 0., 28., 20.]), ("b", [31., 0., 28., 20.])],
    );
}

#[test]
fn a_grid_divides_the_new_width_on_resize() {
    let page = Plain(|ui| {
        ui.grid(2).fill_width().gap(4.).show(|ui| {
            ui.label("a").fill_width();
            ui.label("b").fill_width();
        });
    });
    let mut t = crate::TestUi::new(page, [200., 100.]);
    assert_eq!(t.find("b").rect[0], 102.);
    t.resize([300., 100.]);
    assert_eq!(t.find("b").rect[0], 152.);
    assert_eq!(t.find("a").rect[2], 148.);
}

#[test]
fn scrolling_can_reveal_a_control_but_cannot_undo_an_inner_clip() {
    let page = Plain(|ui| {
        ui.scroll().height(80.).width(160.).show(|ui| {
            ui.block().height(160.);
            ui.button("Below").height(40.);
            ui.row().clip().width(40.).show(|ui| {
                ui.button("Cut").width(110.);
            });
        });
    });
    let t = crate::TestUi::new(page, [200., 120.]);
    let cut = t.clipped_controls();
    assert_eq!(
        cut.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["Cut"]
    );
}
