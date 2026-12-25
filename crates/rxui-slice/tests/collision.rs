//! Regression tests for collision.
use rxui_slice::*;
#[test]
fn collision() {
    // IDs start at one on each thread. Exercise both the original signature and
    // the tagged signature (both sequences below yield 3392306340).
    std::thread::spawn(|| {
        switch(
            [974, 979, 788, 309, 995, 605],
            [858, 909, 472, 24, 760, 817],
        )
    })
    .join()
    .unwrap();
    std::thread::spawn(|| switch([27, 435, 339, 339, 282], [311, 482, 292, 469, 412]))
        .join()
        .unwrap();
}

fn switch<const N: usize>(old: [usize; N], new: [usize; N]) {
    let flag = Value::new(false);
    let values: Vec<_> = (0..1000).map(|_| Value::new(0)).collect();
    let sum = derive({
        let flag = flag.clone();
        let v = values.clone();
        move || {
            let ids = if flag.get() { new } else { old };
            ids.into_iter().map(|i| v[i - 2].get()).sum::<i32>()
        }
    });
    flag.set(true);
    assert_eq!(sum.get(), 0);
    values[new[0] - 2].set(7);
    assert_eq!(sum.get(), 7);
}

#[test]
fn changing_sources_remain_live() {
    let index = Value::new(0usize);
    let values: Vec<_> = (0..257).map(|_| Value::new(0)).collect();
    let current = derive({
        let index = index.clone();
        let values = values.clone();
        move || values[index.get()].get()
    });
    for n in 1..4096 {
        let i = n * 97 % values.len();
        index.set(i);
        assert_eq!(current.get(), values[i].get());
        values[i].set(n);
        assert_eq!(current.get(), n);
    }
}
