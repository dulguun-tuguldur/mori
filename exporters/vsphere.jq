# ABOUTME: Turns govc vm.info records ({path, vm}) into mori import records.
# ABOUTME: Skips templates, prefers IPv4, and drops guest hostnames that aren't FQDNs.

def ipv4: test("^[0-9]{1,3}(\\.[0-9]{1,3}){3}$");

# Guests without FreeIPA often report a short name or localhost; those can't be dialed.
def usable_fqdn: type == "string" and contains(".") and (startswith("localhost") | not);

[ .[]
  | select(.vm != null)
  | select((.vm.config.template // false) | not)
  | .path as $path
  | .vm as $vm
  | ([$vm.guest.ipAddress?] + [$vm.guest.net[]?.ipAddress[]?]
     | map(select(type == "string" and ipv4))
     | first) as $ip
  | {
      key: $vm.self.value,
      name: $vm.name,
      ip: $ip,
      fqdn: ($vm.guest.hostName | if usable_fqdn then . else null end),
      folder: ($path | sub("/[^/]*$"; "")),
      tags: (if $vm.runtime.powerState == "poweredOff" then ["power:off"] else [] end)
    }
]
