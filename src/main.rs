use clap::{Parser, Subcommand};
use sandeep_database::Database;

#[derive(Parser)]
#[command(name = "sdb", version, about = "Sandeep Database command-line client")]
struct Args {
 #[arg(long, default_value = "./sandeep.db", global = true)] db: String,
 #[command(subcommand)] command: Command,
}
#[derive(Subcommand)]
enum Command { Set { key: String, value: String }, Get { key: String }, Delete { key: String }, List }
fn main() -> Result<(), Box<dyn std::error::Error>> {
 let args = Args::parse(); let mut db = Database::open(&args.db)?;
 match args.command {
  Command::Set { key, value } => { db.set(&key, &value)?; println!("OK"); }
  Command::Get { key } => match db.get(&key) { Some(value) => println!("{value}"), None => { eprintln!("Key not found: {key}"); std::process::exit(1); } },
  Command::Delete { key } => if db.delete(&key)? { println!("OK"); } else { println!("Key not found: {key}"); },
  Command::List => for (key, value) in db.list() { println!("{key} = {value}"); },
 }
 Ok(())
}
