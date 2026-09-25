# ABOUTME: Turns NetBox virtual machine API objects into mori import records.
# ABOUTME: key is the NetBox id, ip drops the prefix length, and the role becomes role:<slug>.

[ .[]
  | {
      key: (.id | tostring),
      name: .name,
      ip: ((.primary_ip4 // .primary_ip // {}).address
           | if . then sub("/[0-9]+$"; "") else null end),
      tags: (if .role then ["role:" + .role.slug] else [] end)
    }
]
