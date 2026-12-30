//! Measure insertion independently of parsing, joins and the scheduler.
use lam_runtime::Table;
use std::time::Instant;

fn main() {
    const ROWS: u64 = 250_000;
    let mut table = Table::default();
    for pass in 0..4 {
        let start = Instant::now();
        for i in 0..ROWS {
            let inserted = table.insert(vec![i, i % 31, i % 7, i % 1000]);
            assert_eq!(inserted, pass == 0);
        }
        let elapsed = start.elapsed();
        let kind = if pass == 0 { "unique" } else { "duplicate" };
        println!("{ROWS} {kind} rows in {elapsed:?}");
        assert_eq!(table.rows().len(), ROWS as usize);
        assert_eq!(
            table.delta().len(),
            if pass == 0 { ROWS as usize } else { 0 }
        );
        table.advance();
    }
    for (i, row) in (0..ROWS).zip(table.rows()) {
        assert_eq!(row, &[i, i % 31, i % 7, i % 1000]);
    }
}
