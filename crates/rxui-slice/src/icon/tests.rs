use super::{
    Icon,
    svg_path::{Segment, bounds, parse},
};

use Segment::{Close, Cubic, Line, Move, Quad};

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4
}

#[test]
fn path_data_parses_lines_in_absolute_relative_and_implicitly_repeated_forms() {
    assert_eq!(
        parse("M1 2L3 4 5 6h1v-2H0V0z").unwrap(),
        [
            Move([1., 2.]),
            Line([3., 4.]),
            Line([5., 6.]),
            Line([6., 6.]),
            Line([6., 4.]),
            Line([0., 4.]),
            Line([0., 0.]),
            Close,
        ]
    );
    // Pairs after a move are lines, relative after a relative move; a leading
    // relative move is absolute.
    assert_eq!(
        parse("m1 1 2 2M5 5 6 6").unwrap(),
        [
            Move([1., 1.]),
            Line([3., 3.]),
            Move([5., 5.]),
            Line([6., 6.])
        ]
    );
    // Drawing after a close continues from the contour's start.
    assert_eq!(
        parse("M1 1L2 1Z l1 1").unwrap(),
        [
            Move([1., 1.]),
            Line([2., 1.]),
            Close,
            Move([1., 1.]),
            Line([2., 2.]),
        ]
    );
    // Commas and whitespace separate arguments, also between repeated groups.
    assert_eq!(
        parse(" M 1,2 , 3 4\n\tl-1,-1 ").unwrap(),
        [Move([1., 2.]), Line([3., 4.]), Line([2., 3.])]
    );
}

#[test]
fn path_data_parses_compact_numbers_and_exponents() {
    assert_eq!(
        parse("M1.5.5-1-2").unwrap(),
        [Move([1.5, 0.5]), Line([-1., -2.])]
    );
    assert_eq!(
        parse("M1e1-2E-1L+.5-0.25e+1").unwrap(),
        [Move([10., -0.2]), Line([0.5, -2.5])]
    );
}

#[test]
fn smooth_curves_reflect_the_previous_control_point() {
    let path = parse("M0 0C1 2 3 4 5 5S9 8 10 10s1 1 2 2").unwrap();
    assert_eq!(path[2], Cubic([7., 6.], [9., 8.], [10., 10.]));
    // Relative smooth cubic: c2 and end are relative, c1 reflects (9, 8).
    assert_eq!(path[3], Cubic([11., 12.], [11., 11.], [12., 12.]));
    // Without a previous cubic the first control point is the current point.
    assert_eq!(
        parse("M0 0L1 0S2 2 3 3").unwrap()[2],
        Cubic([1., 0.], [2., 2.], [3., 3.])
    );
    let path = parse("M0 0Q1 1 2 0T4 0t2 0").unwrap();
    assert_eq!(path[2], Quad([3., -1.], [4., 0.]));
    assert_eq!(path[3], Quad([5., 1.], [6., 0.]));
    // A cubic does not seed a smooth quadratic.
    assert_eq!(
        parse("M0 0C1 1 2 1 3 0T5 0").unwrap()[2],
        Quad([3., 0.], [5., 0.])
    );
}

/// The point at `t` of a cubic starting at `p0`.
fn cubic_at(p0: [f32; 2], s: Segment, t: f32) -> [f32; 2] {
    let Cubic(c1, c2, p3) = s else {
        panic!("{s:?} is not a cubic")
    };
    let u = 1. - t;
    let f = |i: usize| {
        u * u * u * p0[i] + 3. * u * u * t * c1[i] + 3. * u * t * t * c2[i] + t * t * t * p3[i]
    };
    [f(0), f(1)]
}

#[test]
fn arcs_become_quarter_turn_cubics_on_the_ellipse() {
    // A half circle of radius 1 around (1, 0): sweep 1 turns through -y (up).
    let path = parse("M0 0A1 1 0 0 1 2 0").unwrap();
    assert_eq!(path.len(), 3);
    let Cubic(_, _, mid) = path[1] else { panic!() };
    assert!(near(mid, [1., -1.]), "{mid:?}");
    let Cubic(_, _, end) = path[2] else { panic!() };
    assert_eq!(end, [2., 0.]);
    let mut from = [0., 0.];
    for &s in &path[1..] {
        for t in [0.25, 0.5, 0.75] {
            let [x, y] = cubic_at(from, s, t);
            let r = ((x - 1.).powi(2) + y * y).sqrt();
            assert!((r - 1.).abs() < 1e-3, "radius {r}");
        }
        let Cubic(_, _, end) = s else { panic!() };
        from = end;
    }
    // Sweep 0 turns the other way.
    let Cubic(_, _, mid) = parse("M0 0A1 1 0 0 0 2 0").unwrap()[1] else {
        panic!()
    };
    assert!(near(mid, [1., 1.]), "{mid:?}");

    // The large-arc flag picks three quarters of the circle over one.
    assert_eq!(parse("M0 0A1 1 0 0 1 1 1").unwrap().len(), 2);
    assert_eq!(parse("M0 0A1 1 0 1 1 1 1").unwrap().len(), 4);

    // Radii too small for the endpoints scale up to a half ellipse.
    let path = parse("M0 0a.5 .5 0 0 1 4 0").unwrap();
    let Cubic(_, _, mid) = path[1] else { panic!() };
    assert!(near(mid, [2., -2.]), "{mid:?}");

    // A rotated ellipse: 2 by 1, rotated 90 degrees, so 1 wide and 2 tall.
    let path = parse("M0 0A2 1 90 0 1 0 4").unwrap();
    let Cubic(_, _, mid) = path[1] else { panic!() };
    assert!(near(mid, [1., 2.]), "{mid:?}");

    // Flags need no separators; zero radii draw a line; a zero-length arc nothing.
    let Some(&Cubic(_, _, end)) = parse("M0 0a1 1 0 0012 0").unwrap().last() else {
        panic!()
    };
    assert_eq!(end, [12., 0.]);
    assert_eq!(
        parse("M0 0A0 1 0 0 1 3 4").unwrap(),
        [Move([0., 0.]), Line([3., 4.])]
    );
    assert_eq!(parse("M1 1A1 1 0 0 1 1 1").unwrap(), [Move([1., 1.])]);
}

#[test]
fn malformed_path_data_reports_the_failing_offset() {
    for (d, offset) in [
        ("L1 1", 0),
        ("M1", 2),
        ("M1 2X3", 4),
        ("M1 2L", 5),
        ("M1e 2", 2),
        ("M1 2A1 1 0 2 0 3 3", 11),
        ("M1 2 Z 3", 7),
        ("M--1 2", 1),
        ("M1 2C1 2 3", 10),
        ("M1e99 0", 1),
    ] {
        let error = parse(d).unwrap_err();
        assert_eq!(error.offset(), offset, "{d}: {error}");
        assert!(error.to_string().contains("invalid icon at byte"));
    }
    assert!(parse("").unwrap().is_empty());
    assert!(Icon::from_svg_path([24., 24.], "M1").is_err());
    for view_box in [[0., 24.], [24., -1.], [f32::NAN, 24.], [f32::INFINITY, 1.]] {
        assert!(Icon::from_svg_path(view_box, "M0 0h1").is_err());
    }
}

#[test]
fn every_built_in_icon_parses_inside_its_view_box() {
    let icons: Vec<Icon> = Icon::built_in().collect();
    assert_eq!(icons.len(), 56);
    let mut names = std::collections::HashSet::new();
    for icon in &icons {
        let name = icon.name().unwrap();
        assert!(names.insert(name), "duplicate {name}");
        assert_eq!(icon.shapes().view_box, [24., 24.]);
        assert!(!icon.is_filled());
        let [x0, y0, x1, y1] =
            bounds(&icon.shapes().segments).unwrap_or_else(|| panic!("{name} is empty"));
        assert!(
            (x1 - x0).max(y1 - y0) > 1.,
            "{name}: {:?}",
            [x0, y0, x1, y1]
        );
        // Two units of margin hold the stroke's half width.
        assert!(
            x0 >= 1. && y0 >= 1. && x1 <= 23. && y1 <= 23.,
            "{name} leaves its view box: {:?}",
            [x0, y0, x1, y1]
        );
    }
    assert_eq!(Icon::X.name(), Some("x"));
    assert_eq!(Icon::FUNNEL.name(), Some("funnel"));
}

#[test]
fn segment_bounds_cover_curves() {
    let b = bounds(&parse("M0 0Q5 10 10 0").unwrap()).unwrap();
    assert!((b[3] - 5.).abs() < 0.01, "{b:?}");
    assert_eq!(bounds(&parse("M3 3").unwrap()), None);
}
#[test]
fn icons_are_numbers_and_equal_paths_are_there_once() {
    let make = |d| Icon::from_svg_path([10., 10.], d).unwrap();
    let (a, b) = (make("M1 1h2"), make("M1 1h3"));
    assert_eq!(a, make("M1 1h2"));
    assert_ne!(a, b);
    assert_ne!(a, Icon::from_svg_path([10., 11.], "M1 1h2").unwrap());
    assert_eq!(a.fill().shapes(), a.shapes());
    assert_eq!((a.fill().stroke(), a.name()), (a, None));
    for icon in Icon::built_in().chain([a, b, b.fill()]) {
        assert_eq!(Icon::from_code(Icon::code(Some(icon))), Some(icon));
    }
    assert_eq!(Icon::from_code(Icon::code(None)), None);
    assert_eq!(format!("{:?}", Icon::X.fill()), "Icon(x, filled)");
    for wrong in [[0., 1.], [1., f32::NAN], [-1., 1.]] {
        assert!(Icon::from_svg_path(wrong, "M0 0h1").is_err());
    }
}
