def timestamp:
  if type == "string" then try fromdateiso8601 catch null else null end;

def required:
  [
    "adr", "png", "wasm",
    "rust (ubuntu-24.04)", "rust (ubuntu-24.04-arm)", "rust (macos-15)",
    "translations (ubuntu-24.04)", "translations (macos-15)"
  ] | sort;

def timed_run:
  . as $run
  | (.created_at | timestamp) as $created
  | (required) as $names
  | [.jobs[]
     | select(.name as $name | $names | index($name))
     | {name, started: (.started_at | timestamp), completed: (.completed_at | timestamp)}]
    as $jobs
  | if $created != null and ($jobs | map(.name) | sort) == $names
       and all($jobs[]; .completed != null and .completed >= $created)
    then
      ($jobs | max_by([.completed, .name])) as $last
      | ($last.started != null and $last.started >= $created and $last.started <= $last.completed)
        as $has_start
      | {
          id: $run.id,
          created: $created,
          elapsed: ($last.completed - $created),
          job: $last.name,
          before_job: (if $has_start then $last.started - $created else null end),
          execution: (if $has_start then $last.completed - $last.started else null end)
        }
    else null
    end;

($since | fromdateiso8601) as $since_time
| [.[]
   | select(.conclusion != "cancelled")
   | select((.created_at | timestamp) as $created | $created == null or $created >= $since_time)
   | timed_run] as $timings
| [$timings[] | select(. != null)] | sort_by([.created, .id]) | reverse | .[:20] as $runs
| ($runs | length) as $count
| {
    count: $count,
    missing: ([$timings[] | select(. == null)] | length),
    p95: (if $count == 0 then null
          else ($runs | map(.elapsed) | sort)[(($count * 95 / 100) | ceil) - 1]
          end),
    runs: $runs
  }
