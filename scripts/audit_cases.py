"""Selection shared by the windowless file audits. A focused run never replaces full evidence."""
from pathlib import Path
import tempfile


def add_case_option(parser):
    parser.add_argument('--case', action='append', dest='cases', metavar='NAME',
                        help='Run only this scenario (repeatable). Use --case list to show names.')


def select_cases(parser, args, scenarios):
    if args.cases == ['list']:
        print('\n'.join(f'{body.__name__}  {name}' for name, body in scenarios))
        raise SystemExit(0)
    unknown = set(args.cases or []) - {body.__name__ for _, body in scenarios}
    if unknown:
        parser.error('Unknown scenario(s): ' + ', '.join(sorted(unknown)) + '. Use --case list.')
    out = args.output_dir.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if not args.cases:
        return out, scenarios
    selected = [(name, body) for name, body in scenarios if body.__name__ in args.cases]
    return Path(tempfile.mkdtemp(prefix='focused-', dir=out)), selected
