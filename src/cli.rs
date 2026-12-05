//! Command-line surface. Everything here is pure parsing and validation: no
//! filesystem or network access, so it is fully unit-testable.

use std::path::PathBuf;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};

use crate::output::Log;

const DEFAULT_STARTUP_SECONDS: u64 = 600;
const DEFAULT_SHUTDOWN_SECONDS: u64 = 15;

const BUILD_ID: &str = match option_env!("PORTABLE_OPENTUNNEL_BUILD_ID") {
    Some(id) if !id.is_empty() => id,
    _ => "dev",
};

#[derive(Debug, Parser)]
#[command(
    name = "portable-opentunnel",
    version = BUILD_ID,
    about = "Expose local services through OpenTunnel from a foreground process",
    long_about = "Expose local services through OpenTunnel.\n\n\
        Works without systemd, root, or an installed OpenTunnel CLI, so it also runs inside Slurm jobs.\n\
        The identity and its random route are saved in the state directory, so the public HTTPS URL \
        stays the same between runs even when the local target changes.\n\n\
        To serve several services from one tunnel, give NAME=TARGET arguments instead of one TARGET. \
        Each is served at https://NAME.<id>.opentunnel.xyz, one URL per line in argument order. \
        Named URLs are readable and therefore guessable; the random URL of a single TARGET is not.",
    after_help = "EXAMPLES:\n  \
        portable-opentunnel ephemeral 3000\n  \
        portable-opentunnel up 3000 --dir ./my-tunnel\n  \
        portable-opentunnel up web=3000 wiki=127.0.0.1:4000 --dir ./my-tunnel\n  \
        portable-opentunnel init --dir ./my-tunnel\n  \
        portable-opentunnel url --dir ./my-tunnel\n  \
        portable-opentunnel url --dir ./my-tunnel web wiki\n  \
        portable-opentunnel delete --dir ./my-tunnel\n\n\
        EXIT STATUS:\n  \
        0 success; 1 operational failure; 2 invalid arguments; 3 no initialized identity;\n  \
        130 after SIGINT; 143 after SIGTERM"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

impl Cli {
    /// Parses the process arguments, exiting with status 2 on invalid input.
    pub fn parse_valid() -> Self {
        Self::try_parse_valid(std::env::args_os()).unwrap_or_else(|error| error.exit())
    }

    /// Parses `args` and applies the rules that span several arguments, which
    /// clap cannot express.
    pub fn try_parse_valid<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let cli = Self::try_parse_from(args)?;
        let (subcommand, checked) = match &cli.command {
            Command::Up { forward, .. } => ("up", forward.routes().map(drop)),
            Command::Ephemeral(forward) => ("ephemeral", forward.routes().map(drop)),
            _ => return Ok(cli),
        };
        if let Err(message) = checked {
            let mut command = Self::command();
            // Building first gives the subcommand its full usage name.
            command.build();
            let command = command
                .find_subcommand_mut(subcommand)
                .expect("the subcommand exists");
            return Err(command.error(ErrorKind::ValueValidation, message));
        }
        Ok(cli)
    }
}

#[derive(Debug, Args)]
pub struct StateArgs {
    /// Exact state directory
    #[arg(long = "dir", value_name = "DIR")]
    pub directory: PathBuf,
}

#[derive(Debug, Args)]
pub struct NetworkArgs {
    /// Extra CA certificate (PEM) to trust for the API and bridge
    #[arg(long, value_name = "PEM")]
    pub ca_cert: Option<PathBuf>,

    /// API origin of a private OpenTunnel service [default: https://opentunnel.xyz]
    #[arg(long, value_name = "URL", value_parser = parse_api)]
    pub api: Option<String>,

    /// Print more diagnostics (credentials are never printed)
    #[arg(long, overrides_with = "verbose")]
    pub verbose: bool,
}

impl NetworkArgs {
    pub fn log(&self) -> Log {
        Log {
            verbose: self.verbose,
        }
    }
}

#[derive(Debug, Args)]
pub struct RunArgs {
    #[command(flatten)]
    pub network: NetworkArgs,

    /// Total seconds to wait for provisioning and, if forwarding, attachment
    #[arg(long, value_name = "SECONDS", default_value_t = DEFAULT_STARTUP_SECONDS,
        value_parser = clap::value_parser!(u64).range(1..))]
    pub startup_timeout: u64,

    #[command(flatten)]
    pub shutdown: ShutdownArgs,
}

#[derive(Debug, Args)]
pub struct ShutdownArgs {
    /// Seconds allowed for shutdown or deletion
    #[arg(long, value_name = "SECONDS", default_value_t = DEFAULT_SHUTDOWN_SECONDS,
        value_parser = clap::value_parser!(u64).range(1..))]
    pub shutdown_timeout: u64,
}

#[derive(Debug, Args)]
pub struct ForwardArgs {
    /// One TARGET for the random URL, or NAME=TARGET per named URL. A target is
    /// a port (on 127.0.0.1) or host:port
    #[arg(value_name = "TARGET | NAME=TARGET", required = true, num_args = 1..,
        value_parser = parse_route_arg)]
    pub routes: Vec<RouteArg>,

    #[command(flatten)]
    pub run: RunArgs,
}

impl ForwardArgs {
    /// The routes to forward, after the rules that span several arguments.
    pub fn routes(&self) -> Result<RouteSpec, String> {
        RouteSpec::from_args(&self.routes)
    }
}

#[derive(Debug, Args)]
pub struct UrlArgs {
    #[command(flatten)]
    pub state: StateArgs,

    /// Print the URL of each named route instead of the random URL
    #[arg(value_name = "NAME", value_parser = parse_route_name)]
    pub names: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Forward in the foreground using a saved, reusable URL
    Up {
        #[command(flatten)]
        state: StateArgs,
        #[command(flatten)]
        forward: ForwardArgs,
    },
    /// Forward with a temporary URL and try to delete it on exit
    Ephemeral(ForwardArgs),
    /// Create or ensure the saved identity and print its URL without forwarding
    Init {
        #[command(flatten)]
        state: StateArgs,
        #[command(flatten)]
        run: RunArgs,
    },
    /// Print the saved URL, or those of named routes, without any network access
    Url(UrlArgs),
    /// Delete a saved identity remotely and remove its state
    Delete {
        #[command(flatten)]
        state: StateArgs,
        #[command(flatten)]
        network: NetworkArgs,
        #[command(flatten)]
        shutdown: ShutdownArgs,
    },
}

/// The resolved local target: always `host:port` by the time it reaches the
/// SDK, so a bare port becomes `127.0.0.1:<port>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

impl Target {
    /// The `host:port` string handed to the SDK route. IPv6 hosts are
    /// bracketed, which is what `parse_target` in the SDK accepts.
    pub fn to_route_target(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_route_target())
    }
}

/// The most routes one bridge may claim (the protocol's `too_many_routes`).
pub const MAX_ROUTES: usize = 128;

/// One forwarding argument: `TARGET` or `NAME=TARGET`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteArg {
    pub name: Option<String>,
    pub target: Target,
}

/// What a forwarding command serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteSpec {
    /// One target at the saved random route.
    Random(Target),
    /// Named routes, in argument order.
    Named(Vec<(String, Target)>),
}

impl RouteSpec {
    fn from_args(args: &[RouteArg]) -> Result<Self, String> {
        let bare = args.iter().filter(|arg| arg.name.is_none()).count();
        match args {
            [] => Err("give a TARGET or NAME=TARGET".to_owned()),
            [RouteArg { name: None, target }] => Ok(Self::Random(target.clone())),
            _ if bare == args.len() => Err("name each route, e.g. web=3000 wiki=4000".to_owned()),
            _ if bare > 0 => {
                Err("use either one TARGET or NAME=TARGET arguments, not both".to_owned())
            }
            _ if args.len() > MAX_ROUTES => Err(format!(
                "at most {MAX_ROUTES} routes can be served at once, but {} were given",
                args.len()
            )),
            _ => {
                let mut named: Vec<(String, Target)> = Vec::with_capacity(args.len());
                for RouteArg { name, target } in args {
                    let name = name.clone().unwrap_or_default();
                    if named.iter().any(|(existing, _)| *existing == name) {
                        return Err(format!("route name '{name}' is given twice"));
                    }
                    named.push((name, target.clone()));
                }
                Ok(Self::Named(named))
            }
        }
    }
}

/// Parses `TARGET` or `NAME=TARGET`. A target never contains `=`, so the first
/// `=` always separates the name.
pub fn parse_route_arg(value: &str) -> Result<RouteArg, String> {
    match value.split_once('=') {
        None => Ok(RouteArg {
            name: None,
            target: parse_target(value)?,
        }),
        Some((name, target)) => Ok(RouteArg {
            name: Some(parse_route_name(name)?),
            target: parse_target(target)?,
        }),
    }
}

/// A route name: one DNS label, as the SDK accepts it. The bare tunnel
/// hostname (`@`) is refused because it appears in public certificate logs.
pub fn parse_route_name(name: &str) -> Result<String, String> {
    if name == opentunnel::protocol::names::ROOT_ROUTE {
        return Err(
            "route name '@' (the bare tunnel hostname) is not supported; choose a name".to_owned(),
        );
    }
    if name.is_empty() {
        return Err("the route name is empty; use NAME=TARGET".to_owned());
    }
    // The SDK accepts these, but one reads like a port: `url 3000` is far more
    // likely a misplaced target than a route name.
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "route name '{name}' looks like a port; a name cannot consist only of digits"
        ));
    }
    if !opentunnel::protocol::names::is_valid_route(name) {
        return Err(format!(
            "invalid route name '{name}': use lowercase letters, digits, and hyphens \
             (at most 63, starting and ending with a letter or digit)"
        ));
    }
    Ok(name.to_owned())
}

/// Parses `3000`, `127.0.0.1:8080`, `localhost:8080`, `example.test:443`, or
/// `[::1]:8080`.
pub fn parse_target(value: &str) -> Result<Target, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("the local target is empty".to_owned());
    }

    // A bare port, with no host part.
    if !value.contains(':') {
        let port = parse_port(value)?;
        return Ok(Target {
            host: "127.0.0.1".to_owned(),
            port,
        });
    }

    let (host, port) = if let Some(rest) = value.strip_prefix('[') {
        let (host, after) = rest.split_once(']').ok_or_else(|| {
            format!("invalid target '{value}': a bracketed IPv6 address must end with ']'")
        })?;
        let port = after
            .strip_prefix(':')
            .ok_or_else(|| format!("invalid target '{value}': expected [IPv6]:port"))?;
        // Parse it fully: a merely plausible string such as `:::` would pass
        // here and only fail when a visitor connects.
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(format!(
                "invalid target '{value}': '{host}' is not an IPv6 address"
            ));
        }
        (host.to_owned(), port)
    } else {
        let (host, port) = value
            .rsplit_once(':')
            .ok_or_else(|| format!("invalid target '{value}': use a port or host:port"))?;
        if host.is_empty() {
            return Err(format!("invalid target '{value}': the host is empty"));
        }
        if host.contains(':') {
            return Err(format!(
                "invalid target '{value}': bracket an IPv6 address as [addr]:port"
            ));
        }
        if !host
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        {
            return Err(format!(
                "invalid target '{value}': '{host}' is not a hostname or address"
            ));
        }
        (host.to_owned(), port)
    };

    let port = parse_port(port)?;
    Ok(Target { host, port })
}

fn parse_port(value: &str) -> Result<u16, String> {
    let port: u16 = value
        .parse()
        .map_err(|_| format!("invalid port '{value}': expected a number from 1 to 65535"))?;
    if port == 0 {
        return Err("invalid port '0': expected 1 to 65535".to_owned());
    }
    Ok(port)
}

/// Accepts an http(s) origin and returns it normalized (lowercase host, no
/// default port, no trailing slash), so equal origins compare equal.
fn parse_api(api: &str) -> Result<String, String> {
    let url = url::Url::parse(api).map_err(|error| error.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https are supported".to_owned());
    }
    if url.host().is_none() {
        return Err("the URL has no host".to_owned());
    }
    // The SDK joins absolute API paths onto the base, discarding any prefix.
    if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
        return Err(
            "use an origin only, such as http://127.0.0.1:8080, without a path, query, or fragment"
                .to_owned(),
        );
    }
    Ok(url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    fn parse_ephemeral(args: &[&str]) -> ForwardArgs {
        let Command::Ephemeral(forward) = Cli::try_parse_valid(args).unwrap().command else {
            panic!("expected ephemeral");
        };
        forward
    }

    fn loopback(port: u16) -> Target {
        Target {
            host: "127.0.0.1".into(),
            port,
        }
    }

    fn ephemeral_routes(routes: &[&str]) -> RouteSpec {
        let mut args = vec!["p", "ephemeral"];
        args.extend_from_slice(routes);
        parse_ephemeral(&args).routes().unwrap()
    }

    /// The message of an argument error, which must exit 2.
    fn usage_error(args: &[&str]) -> String {
        let error = Cli::try_parse_valid(args).unwrap_err();
        assert_eq!(error.exit_code(), 2, "{args:?}: {error}");
        error.to_string()
    }

    #[test]
    fn bare_port_targets_loopback() {
        let cli = Cli::try_parse_valid(["p", "up", "3000", "--dir", "./state"]).unwrap();
        let Command::Up { state, forward } = cli.command else {
            panic!("expected up");
        };
        assert_eq!(state.directory, PathBuf::from("./state"));
        assert_eq!(forward.routes(), Ok(RouteSpec::Random(loopback(3000))));
    }

    #[test]
    fn host_and_port_targets_are_kept() {
        for (input, host, port) in [
            ("127.0.0.1:8080", "127.0.0.1", 8080),
            ("localhost:8080", "localhost", 8080),
            ("example.test:443", "example.test", 443),
            ("my_host:51234", "my_host", 51234),
            ("[::1]:8080", "::1", 8080),
            ("[2001:db8::1]:9000", "2001:db8::1", 9000),
            ("[::]:80", "::", 80),
            ("[::ffff:127.0.0.1]:80", "::ffff:127.0.0.1", 80),
            ("[1:2:3:4:5:6:7:8]:80", "1:2:3:4:5:6:7:8", 80),
        ] {
            let target = parse_target(input).unwrap();
            assert_eq!(target.host, host, "{input}");
            assert_eq!(target.port, port, "{input}");
        }
    }

    #[test]
    fn ipv6_route_targets_are_bracketed() {
        let target = parse_target("[::1]:8080").unwrap();
        assert_eq!(target.to_route_target(), "[::1]:8080");
        let target = parse_target("3000").unwrap();
        assert_eq!(target.to_route_target(), "127.0.0.1:3000");
    }

    #[test]
    fn invalid_targets_are_rejected() {
        for input in [
            "0",
            "65536",
            "abc",
            "-1",
            "",
            ":3000",
            "host:",
            "host:0",
            "host:notaport",
            "[::1]",
            "[::1]8080",
            "::1:8080",
            "host:3000:4000",
            "[zz]:3000",
            "bad host:3000",
            "[]:80",
            "[:::]:80",
            "[1:2]:80",
            "[::1::2]:80",
            "[12345::1]:80",
            "[1:2:3:4:5:6:7:8:9]:80",
            "[127.0.0.1]:80",
            "[fe80::1%eth0]:80",
        ] {
            assert!(parse_target(input).is_err(), "{input} should be invalid");
        }
    }

    #[test]
    fn ephemeral_has_no_directory_option() {
        let forward = parse_ephemeral(&["p", "ephemeral", "3000"]);
        assert_eq!(forward.routes(), Ok(RouteSpec::Random(loopback(3000))));
        let error =
            Cli::try_parse_valid(["p", "ephemeral", "3000", "--dir", "./state"]).unwrap_err();
        assert_eq!(error.kind(), clap::error::ErrorKind::UnknownArgument);
    }

    #[test]
    fn forwarding_requires_a_target() {
        for args in [&["p", "ephemeral"][..], &["p", "up", "--dir", "./state"]] {
            let error = Cli::try_parse_valid(args).unwrap_err();
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::MissingRequiredArgument
            );
            assert!(
                error.to_string().contains("<TARGET | NAME=TARGET>"),
                "{error}"
            );
        }
    }

    #[test]
    fn named_routes_keep_their_order_and_targets() {
        assert_eq!(
            ephemeral_routes(&["wiki=4000", "web=localhost:3000", "v6=[::1]:80"]),
            RouteSpec::Named(vec![
                ("wiki".into(), loopback(4000)),
                (
                    "web".into(),
                    Target {
                        host: "localhost".into(),
                        port: 3000
                    }
                ),
                (
                    "v6".into(),
                    Target {
                        host: "::1".into(),
                        port: 80
                    }
                ),
            ])
        );
    }

    #[test]
    fn one_named_route_is_allowed_and_names_may_share_a_target() {
        assert_eq!(
            ephemeral_routes(&["web=3000"]),
            RouteSpec::Named(vec![("web".into(), loopback(3000))])
        );
        assert_eq!(
            ephemeral_routes(&["a=3000", "b=3000"]),
            RouteSpec::Named(vec![
                ("a".into(), loopback(3000)),
                ("b".into(), loopback(3000))
            ])
        );
        assert!(matches!(
            ephemeral_routes(&["1-2=3000"]),
            RouteSpec::Named(_)
        ));
        let longest = "a".repeat(63);
        let arg = format!("{longest}=1");
        assert!(matches!(ephemeral_routes(&[&arg]), RouteSpec::Named(_)));
    }

    #[test]
    fn up_accepts_named_routes_too() {
        let cli = Cli::try_parse_valid(["p", "up", "web=3000", "wiki=4000", "--dir", "s"]).unwrap();
        let Command::Up { forward, .. } = cli.command else {
            panic!("expected up");
        };
        assert!(matches!(forward.routes(), Ok(RouteSpec::Named(named)) if named.len() == 2));
    }

    #[test]
    fn several_bare_targets_must_be_named() {
        let message = usage_error(&["p", "ephemeral", "3000", "4000"]);
        assert!(message.contains("name each route"), "{message}");
        let message = usage_error(&["p", "up", "3000", "4000", "--dir", "s"]);
        assert!(message.contains("name each route"), "{message}");
    }

    #[test]
    fn bare_and_named_targets_cannot_be_mixed() {
        for args in [
            &["p", "ephemeral", "3000", "web=4000"][..],
            &["p", "ephemeral", "web=4000", "3000"],
        ] {
            let message = usage_error(args);
            assert!(message.contains("not both"), "{message}");
        }
    }

    #[test]
    fn duplicate_route_names_are_rejected() {
        let message = usage_error(&["p", "ephemeral", "web=3000", "web=4000"]);
        assert!(message.contains("'web' is given twice"), "{message}");
    }

    #[test]
    fn invalid_route_names_are_rejected() {
        let too_long = format!("{}=3000", "a".repeat(64));
        for arg in [
            "Web=3000",
            "web-=3000",
            "we_b=3000",
            "a.b=3000",
            "3000=4000",
            "=3000",
            "@=3000",
            too_long.as_str(),
        ] {
            let message = usage_error(&["p", "ephemeral", arg]);
            assert!(message.contains("route name"), "{arg}: {message}");
        }
        assert!(usage_error(&["p", "ephemeral", "@=3000"]).contains("not supported"));
        let message = usage_error(&["p", "ephemeral", "--", "-web=3000"]);
        assert!(message.contains("route name"), "{message}");
    }

    #[test]
    fn a_named_route_still_needs_a_valid_target() {
        for arg in ["web=", "web=0", "web=host:", "web=a=b", "web=[:::]:80"] {
            usage_error(&["p", "ephemeral", arg]);
        }
    }

    #[test]
    fn too_many_routes_are_rejected() {
        let routes: Vec<String> = (0..=MAX_ROUTES)
            .map(|index| format!("r{index}=3000"))
            .collect();
        let mut args = vec!["p", "ephemeral"];
        args.extend(routes.iter().map(String::as_str));
        let message = usage_error(&args);
        assert!(message.contains("at most 128 routes"), "{message}");
        args.pop();
        assert!(
            Cli::try_parse_valid(&args).is_ok(),
            "128 routes are allowed"
        );
    }

    #[test]
    fn url_takes_optional_route_names() {
        let Command::Url(url) = Cli::try_parse_valid(["p", "url", "--dir", "s"])
            .unwrap()
            .command
        else {
            panic!("expected url");
        };
        assert!(url.names.is_empty());
        let Command::Url(url) = Cli::try_parse_valid(["p", "url", "--dir", "s", "web", "wiki"])
            .unwrap()
            .command
        else {
            panic!("expected url");
        };
        assert_eq!(url.names, ["web", "wiki"]);
        for name in ["Web", "@", "3000=x", "3000"] {
            let message = usage_error(&["p", "url", "--dir", "s", name]);
            assert!(message.contains("route name"), "{name}: {message}");
        }
    }

    #[test]
    fn zero_timeouts_are_rejected() {
        for flag in ["--startup-timeout", "--shutdown-timeout"] {
            let error = Cli::try_parse_valid(["p", "ephemeral", "3000", flag, "0"]).unwrap_err();
            assert_eq!(error.exit_code(), 2);
            assert!(error.to_string().contains(flag), "{error}");
        }
    }

    #[test]
    fn timeouts_are_parsed() {
        let forward = parse_ephemeral(&[
            "p",
            "ephemeral",
            "3000",
            "--startup-timeout",
            "30",
            "--shutdown-timeout",
            "5",
        ]);
        assert_eq!(forward.run.startup_timeout, 30);
        assert_eq!(forward.run.shutdown.shutdown_timeout, 5);
    }

    #[test]
    fn api_override_is_validated() {
        for (api, origin) in [
            ("http://127.0.0.1:1", "http://127.0.0.1:1"),
            ("http://127.0.0.1:1/", "http://127.0.0.1:1"),
            ("HTTPS://Tunnel.Example:443/", "https://tunnel.example"),
            ("http://[::1]:8080", "http://[::1]:8080"),
        ] {
            let forward = parse_ephemeral(&["p", "ephemeral", "3000", "--api", api]);
            assert_eq!(forward.run.network.api.as_deref(), Some(origin), "{api}");
        }
        for api in ["ftp://host", "not a url"] {
            let error = Cli::try_parse_valid(["p", "ephemeral", "3000", "--api", api]).unwrap_err();
            assert_eq!(error.exit_code(), 2);
            assert!(error.to_string().contains("--api"), "{error}");
        }
    }

    #[test]
    fn api_override_must_be_an_origin() {
        // The SDK joins absolute paths onto the base, discarding a base path,
        // so a prefix would silently target the wrong endpoint.
        for api in [
            "http://127.0.0.1:8080/prefix",
            "http://127.0.0.1:8080/prefix/",
            "http://127.0.0.1:8080?x=1",
            "http://127.0.0.1:8080#frag",
        ] {
            let error = Cli::try_parse_valid(["p", "ephemeral", "3000", "--api", api]).unwrap_err();
            assert_eq!(error.exit_code(), 2, "{api} should be rejected");
            assert!(error.to_string().contains("origin only"), "{error}");
        }
    }

    #[test]
    fn a_repeated_verbose_flag_is_accepted() {
        let cli =
            Cli::try_parse_valid(["p", "delete", "--dir", "s", "--verbose", "--verbose"]).unwrap();
        assert!(matches!(cli.command, Command::Delete { network, .. } if network.verbose));
    }

    #[test]
    fn version_reports_the_build_id() {
        let version = Cli::try_parse_valid(["p", "--version"]).unwrap_err();
        assert_eq!(
            version.to_string(),
            format!("portable-opentunnel {BUILD_ID}\n")
        );
    }
}
