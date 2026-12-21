fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::env::args().nth(1).ok_or("expected two amounts")?;
    let (expected, actual) = input.split_once(',').ok_or("missing comma")?;
    let delta = arithmetic::difference(expected.parse()?, actual.parse()?);
    println!("{}", delta.ok_or("difference outside i64 range")?);
    Ok(())
}
