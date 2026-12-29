use std::env;
use std::process;

fn main() {
    dotenvy::dotenv().ok();
    println!("cargo:rerun-if-changed=.env");

    if let Ok(ssid) = env::var("SSID") {
        println!("cargo:rustc-env=SSID={ssid}");
    }
    if let Ok(password) = env::var("PASSWORD") {
        println!("cargo:rustc-env=PASSWORD={password}");
    }

    linker_be_nice();
    println!("cargo:rustc-link-arg=-Tlinkall.x");
}

fn linker_be_nice() {
    let args: Vec<String> = env::args().collect();
    if args.len() > 1 {
        let kind = &args[1];
        let what = &args[2];

        match kind.as_str() {
            "undefined-symbol" => match what.as_str() {
                s if s.starts_with("_defmt_") => {
                    eprintln!(
                        "`defmt` not found: add `defmt.x` as a linker script and `use defmt_rtt as _;`"
                    );
                }
                "_stack_start" => {
                    eprintln!("Is the linker script `linkall.x` missing?");
                }
                s if s.starts_with("esp_rtos_") => {
                    eprintln!(
                        "`esp-radio` has no scheduler enabled: initialize `esp-rtos` or provide a scheduler."
                    );
                }
                "embedded_test_linker_file_not_added_to_rustflags" => {
                    eprintln!("`embedded-test` not found: add `embedded-test.x` for tests.");
                }
                "free"
                | "malloc"
                | "calloc"
                | "get_free_internal_heap_size"
                | "malloc_internal"
                | "realloc_internal"
                | "calloc_internal"
                | "free_internal" => {
                    eprintln!(
                        "Missing allocator symbols: ensure `esp-alloc` is enabled with `compat`."
                    );
                }
                _ => (),
            },
            _ => process::exit(1),
        }

        process::exit(0);
    }

    println!(
        "cargo:rustc-link-arg=--error-handling-script={}",
        env::current_exe().unwrap().display()
    );
}
