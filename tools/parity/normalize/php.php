<?php

/**
 * Differential normalizer — PHP side.
 *
 * Must produce byte-identical output to the Rust implementation in
 * tools/parity/src/normalize.rs. Both read ../normalize/spec.json.
 *
 * Usage:
 *   php tools/parity/normalize/php.php <input.json >output.json
 */

declare(strict_types=1);

namespace Parity\Normalize;

final class Normalizer
{
    /** @var array<string, mixed> */
    private array $spec;

    /** @var array<string, string> */
    private array $tokens = [];

    /** @param array<string, mixed> $spec */
    public function __construct(array $spec)
    {
        $this->spec = $spec;
    }

    public static function fromSpecFile(string $path): self
    {
        $raw = file_get_contents($path);
        if ($raw === false) {
            throw new \RuntimeException("Cannot read normalization spec: {$path}");
        }

        /** @var array<string, mixed> $spec */
        $spec = json_decode($raw, true, 512, JSON_THROW_ON_ERROR);

        return new self($spec);
    }

    /**
     * @param  array<string, mixed>  $payload  A raw differential observation:
     *                                         status, headers, body, state, side_effects.
     * @return array<string, mixed>
     */
    public function apply(array $payload): array
    {
        $normalized = [];

        foreach (['status', 'headers', 'body', 'state', 'side_effects'] as $section) {
            if (! array_key_exists($section, $payload)) {
                continue;
            }

            $normalized[$section] = $this->section($section, $payload[$section]);
        }

        return $this->sortKeys($normalized);
    }

    private function headerAllowlist(): array
    {
        $list = $this->spec['rules']['header_allowlist'] ?? [];

        return array_map(static fn (mixed $v): string => strtolower((string) $v), is_array($list) ? $list : []);
    }

    private function idFields(): array
    {
        $list = $this->spec['id_fields'] ?? [];

        return array_map(static fn (mixed $v): string => (string) $v, is_array($list) ? $list : []);
    }

    private function secretFields(): array
    {
        $list = $this->spec['rules']['tokenize_secrets']['fields'] ?? [];

        return array_map(static fn (mixed $v): string => (string) $v, is_array($list) ? $list : []);
    }

    private function rule(string $name, string $key, mixed $fallback = null): mixed
    {
        return $this->spec['rules'][$name][$key] ?? $fallback;
    }

    private function section(string $section, mixed $value): mixed
    {
        return $this->sortKeys($this->walk($section, '', $value));
    }

    private function walk(string $section, string $key, mixed $value): mixed
    {
        if (is_array($value)) {
            $isList = array_keys($value) === range(0, count($value) - 1, 1) || $value === [];

            if (in_array($key, $this->idFields(), true) || in_array($key, $this->secretFields(), true)) {
                return $this->token('*', $key, $value);
            }

            if ($isList) {
                return array_map(fn (mixed $inner): mixed => $this->walk($section, $key, $inner), $value);
            }

            $out = [];
            foreach ($value as $k => $v) {
                $out[(string) $k] = $this->walk($section, (string) $k, $v);
            }

            return $out;
        }

        if (in_array($key, $this->idFields(), true) || in_array($key, $this->secretFields(), true)) {
            return $this->token('*', $key, $value);
        }

        if ((bool) $this->rule('coerce_number_forms', 'enabled', false)) {
            if (is_int($value) || is_float($value) || (is_string($value) && preg_match('/^-?\d+(\.\d+)?$/', $value) === 1)) {
                return $this->canonicalNumber($value);
            }
        }

        if (is_string($value) && (bool) $this->rule('truncate_timestamps', 'enabled', false) && $this->looksLikeTimestamp($value)) {
            return $this->truncateTimestamp($value);
        }

        if (is_string($value) && (bool) $this->rule('drop_absolute_hosts', 'enabled', false) && str_starts_with($value, 'http')) {
            return $this->stripOrigin($value);
        }

        if (is_string($value) && $section === 'headers') {
            return $value;
        }

        return $value;
    }

    private function token(string $scope, string $field, mixed $value): string
    {
        if ($value === null) {
            return '<null>';
        }

        $raw = is_scalar($value) ? (string) $value : json_encode($value, JSON_UNESCAPED_SLASHES);
        if ($raw === false || $raw === '') {
            return '<empty>';
        }

        $bucket = $scope.':'.$field;
        if (! isset($this->tokens[$bucket][$raw])) {
            $this->tokens[$bucket][$raw] = strtolower($bucket).'#'.(count($this->tokens[$bucket] ?? []) + 1);
        }

        return $this->tokens[$bucket][$raw];
    }

    private function canonicalNumber(int|float|string $value): string
    {
        $text = (string) $value;
        if (str_contains($text, '.')) {
            $text = rtrim(rtrim($text, '0'), '.');
        }

        return $text === '-0' ? '0' : $text;
    }

    private function looksLikeTimestamp(string $value): bool
    {
        return preg_match('/^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})?$/', $value) === 1;
    }

    private function truncateTimestamp(string $value): string
    {
        return preg_replace('/(\d{2}:\d{2}:\d{2})\.\d+/', '$1', $value) ?? $value;
    }

    private function stripOrigin(string $value): string
    {
        $parts = parse_url($value);

        if ($parts === false || ! isset($parts['path'])) {
            return $value;
        }

        $path = $parts['path'];
        if (isset($parts['query'])) {
            $path .= '?'.$parts['query'];
        }

        return $path;
    }

    /**
     * @param  mixed  $value
     * @return mixed
     */
    private function sortKeys(mixed $value): mixed
    {
        if (! is_array($value)) {
            return $value;
        }

        $isList = array_keys($value) === range(0, count($value) - 1, 1) || $value === [];
        if ($isList) {
            return array_map(fn (mixed $inner): mixed => $this->sortKeys($inner), $value);
        }

        if ((bool) $this->rule('sort_object_keys', 'enabled', false)) {
            ksort($value, SORT_STRING);
        }

        foreach ($value as $k => $v) {
            $value[$k] = $this->sortKeys($v);
        }

        return $value;
    }

    /**
     * @param  array<string, mixed>  $headers
     * @return array<string, mixed>
     */
    public function filterHeaders(array $headers): array
    {
        $allow = $this->headerAllowlist();
        $out = [];

        foreach ($headers as $name => $value) {
            $key = strtolower((string) $name);
            if (! in_array($key, $allow, true)) {
                continue;
            }

            $out[$key] = is_array($value) ? implode(', ', array_map('strval', $value)) : (string) $value;
        }

        return $out;
    }
}

if (PHP_SAPI === 'cli' && realpath((string) ($_SERVER['SCRIPT_FILENAME'] ?? '')) === __FILE__) {
    $specPath = dirname(__DIR__, 1).'/normalize/spec.json';
    $normalizer = Normalizer::fromSpecFile($specPath);

    $raw = stream_get_contents(STDIN);
    if ($raw === false) {
        fwrite(STDERR, "Cannot read stdin\n");
        exit(1);
    }

    /** @var array<string, mixed> $payload */
    $payload = json_decode($raw, true, 512, JSON_THROW_ON_ERROR);

    if (isset($payload['headers']) && is_array($payload['headers'])) {
        $payload['headers'] = $normalizer->filterHeaders($payload['headers']);
    }

    echo json_encode(
        $normalizer->apply($payload),
        JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT
    )."\n";
}
